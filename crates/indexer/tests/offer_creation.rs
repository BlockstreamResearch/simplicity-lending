mod common;

use common::db_state::{block_processor, dump_chain_state, dump_indexer_state, index_block};
use common::vault_tracking::{
    TRACKABLE_PROTOCOL_FEE_RATE, explicit_output, fetch_offer_status, offer_lending_params,
};
use common::{
    acceptance_tx_for, non_op_return_script, offer_model, outpoint_with_txid_byte,
    seed_offer_utxo_row, seed_pending_offer, unspent_offer_utxo,
};
use lending_contracts::programs::lending::{LendingOffer, LendingOfferParameters, OfferParameters};
use lending_contracts::programs::program::{MetadataProgram, SimplexProgram};
use lending_contracts::programs::script_auth::ScriptAuth;
use lending_indexer::models::{OfferStatus, UtxoType};
use simplex::simplicityhl::elements::{
    AssetIssuance, LockTime, OutPoint, Script, Transaction, TxIn, TxOut, confidential,
};
use sqlx::PgPool;

const PARENT: u64 = 100;
const BLOCK: u64 = PARENT + 1;

const BORROWER_NFT_VOUT: u32 = 0;
const LENDER_NFT_VOUT: u32 = 1;
const PENDING_OFFER_VOUT: u32 = 3;

/// An input issuing a single unit of a new asset.
fn nft_issuance_input(vout: u32) -> TxIn {
    TxIn {
        previous_output: outpoint_with_txid_byte(0xc0, vout),
        asset_issuance: AssetIssuance {
            amount: confidential::Value::Explicit(1),
            ..AssetIssuance::null()
        },
        ..Default::default()
    }
}

/// Parameters of the offer [`creation_tx`] makes, with the NFTs that transaction issues.
fn creation_params(protocol_fee_rate: u16) -> LendingOfferParameters {
    let params = offer_lending_params(&offer_model(0, 0)).expect("valid lending parameters");

    LendingOfferParameters {
        borrower_nft_asset_id: nft_issuance_input(0).issuance_ids().0,
        lender_nft_asset_id: nft_issuance_input(1).issuance_ids().0,
        offer_parameters: OfferParameters {
            protocol_fee_rate,
            ..params.offer_parameters
        },
        ..params
    }
}

/// Creates an offer from two wallet inputs that issue its NFTs.
fn creation_tx(params: LendingOfferParameters) -> Transaction {
    let offer = LendingOffer::new_pending(params);

    Transaction {
        version: 2,
        lock_time: LockTime::ZERO,
        input: vec![nft_issuance_input(0), nft_issuance_input(1)],
        output: vec![
            explicit_output(params.borrower_nft_asset_id, 1, non_op_return_script()),
            explicit_output(
                params.lender_nft_asset_id,
                1,
                ScriptAuth::from_simplex_program(&offer).get_script_pubkey(),
            ),
            TxOut {
                script_pubkey: Script::new_op_return(&offer.encode_metadata_op_return()),
                ..Default::default()
            },
            explicit_output(
                params.collateral_asset_id,
                params.offer_parameters.collateral_amount,
                offer.get_script_pubkey(),
            ),
        ],
    }
}

async fn single_offer_id(pool: &PgPool) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar("SELECT id FROM offers")
        .fetch_one(pool)
        .await?)
}

#[sqlx::test]
async fn offer_is_indexed_with_its_utxo_and_participants(pool: PgPool) -> anyhow::Result<()> {
    let params = creation_params(TRACKABLE_PROTOCOL_FEE_RATE);
    let tx = creation_tx(params);
    let txid = tx.txid().as_byte_array().to_vec();
    let mut processor = block_processor(&pool).await?;

    index_block(&mut processor, BLOCK, std::slice::from_ref(&tx)).await?;

    let offer_id = single_offer_id(&pool).await?;
    let (created_at_txid, borrower_nft, lender_nft, status): (
        Vec<u8>,
        Vec<u8>,
        Vec<u8>,
        OfferStatus,
    ) = sqlx::query_as(
        "SELECT created_at_txid, borrower_nft_asset_id, lender_nft_asset_id, current_status \
         FROM offers",
    )
    .fetch_one(&pool)
    .await?;
    assert_eq!(created_at_txid, txid);
    assert_eq!(borrower_nft, params.borrower_nft_asset_id.to_byte_array());
    assert_eq!(lender_nft, params.lender_nft_asset_id.to_byte_array());
    assert_eq!(status, OfferStatus::Pending);

    let utxos: Vec<(i64, Vec<u8>, i32, String)> =
        sqlx::query_as("SELECT offer_id, txid, vout, utxo_type::text FROM offer_utxos")
            .fetch_all(&pool)
            .await?;
    assert_eq!(
        utxos,
        [(
            offer_id,
            txid.clone(),
            PENDING_OFFER_VOUT as i32,
            "pending_offer".to_string()
        )]
    );

    let participants: Vec<(i32, String, Vec<u8>)> = sqlx::query_as(
        "SELECT vout, participant_type::text, script_pubkey \
         FROM offer_participants WHERE offer_id = $1 AND txid = $2 ORDER BY vout",
    )
    .bind(offer_id)
    .bind(&txid)
    .fetch_all(&pool)
    .await?;
    let expected = [(BORROWER_NFT_VOUT, "borrower"), (LENDER_NFT_VOUT, "lender")].map(
        |(vout, participant_type)| {
            (
                vout as i32,
                participant_type.to_string(),
                tx.output[vout as usize].script_pubkey.to_bytes(),
            )
        },
    );
    assert_eq!(participants, expected);

    Ok(())
}

#[sqlx::test]
async fn created_offer_is_tracked_from_the_same_block(pool: PgPool) -> anyhow::Result<()> {
    let params = creation_params(TRACKABLE_PROTOCOL_FEE_RATE);
    let creation = creation_tx(params);
    let acceptance = acceptance_tx_for(params, OutPoint::new(creation.txid(), PENDING_OFFER_VOUT));
    let mut processor = block_processor(&pool).await?;

    index_block(&mut processor, BLOCK, &[creation, acceptance]).await?;

    assert_eq!(
        fetch_offer_status(&pool, single_offer_id(&pool).await?).await?,
        OfferStatus::Active
    );

    Ok(())
}

/// A borrower can collect the principal of one loan and ask for the next one at once.
#[sqlx::test]
async fn offer_created_while_claiming_principal_is_indexed(pool: PgPool) -> anyhow::Result<()> {
    let (old_offer_id, _) = seed_pending_offer(&pool, 1, 50).await?;
    let principal = outpoint_with_txid_byte(0xd0, 1);
    seed_offer_utxo_row(
        &pool,
        &unspent_offer_utxo(old_offer_id, principal, UtxoType::BorrowerPrincipal, 60),
    )
    .await?;

    let mut tx = creation_tx(creation_params(TRACKABLE_PROTOCOL_FEE_RATE));
    tx.input.push(TxIn {
        previous_output: principal,
        ..Default::default()
    });
    let mut processor = block_processor(&pool).await?;

    index_block(&mut processor, BLOCK, std::slice::from_ref(&tx)).await?;

    let new_offers: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM offers WHERE created_at_txid = $1")
            .bind(tx.txid().as_byte_array().to_vec())
            .fetch_one(&pool)
            .await?;
    assert_eq!(new_offers, 1);

    let unspent_principals: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM offer_utxos \
         WHERE utxo_type = 'borrower_principal' AND spent_txid IS NULL",
    )
    .fetch_one(&pool)
    .await?;
    assert_eq!(unspent_principals, 0);

    Ok(())
}

#[sqlx::test]
async fn offer_from_a_rolled_back_block_is_indexed_again(pool: PgPool) -> anyhow::Result<()> {
    let creation = creation_tx(creation_params(TRACKABLE_PROTOCOL_FEE_RATE));
    let mut processor = block_processor(&pool).await?;
    index_block(&mut processor, PARENT, &[]).await?;
    let before = dump_indexer_state(&pool).await?;

    index_block(&mut processor, BLOCK, std::slice::from_ref(&creation)).await?;
    let indexed = dump_chain_state(&pool).await?;

    processor.rollback_block(BLOCK).await?;
    assert_eq!(dump_indexer_state(&pool).await?, before);

    processor.reload_caches().await?;
    index_block(&mut processor, BLOCK, &[creation]).await?;
    assert_eq!(dump_chain_state(&pool).await?, indexed);

    Ok(())
}

#[sqlx::test]
async fn lookalike_creations_are_not_indexed(pool: PgPool) -> anyhow::Result<()> {
    let valid = creation_tx(creation_params(TRACKABLE_PROTOCOL_FEE_RATE));

    let mut existing_nft = valid.clone();
    existing_nft.input[1].asset_issuance = AssetIssuance::null();

    let mut two_nft_units = valid.clone();
    two_nft_units.input[0].asset_issuance.amount = confidential::Value::Explicit(2);

    let mut no_metadata = valid;
    no_metadata.output[2].script_pubkey = Script::new_op_return(b"not an offer");

    let rate_not_allowed = creation_tx(creation_params(TRACKABLE_PROTOCOL_FEE_RATE + 1));

    let mut processor = block_processor(&pool).await?;
    index_block(
        &mut processor,
        BLOCK,
        &[existing_nft, two_nft_units, no_metadata, rate_not_allowed],
    )
    .await?;

    let offers: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM offers")
        .fetch_one(&pool)
        .await?;
    assert_eq!(offers, 0);

    Ok(())
}
