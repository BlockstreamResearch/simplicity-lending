#![allow(dead_code)]

use anyhow::Context;
use lending_contracts::programs::lending::{LendingOffer, LendingOfferParameters};
use lending_contracts::programs::program::SimplexProgram;
use lending_indexer::indexer::{
    insert_factory, insert_offer, insert_offer_utxo, insert_participant_utxo,
    update_factory_status, update_offer_status,
};
use lending_indexer::models::{
    FactoryModel, FactoryStatus, OfferModel, OfferParticipantModel, OfferStatus, OfferUtxoModel,
    ParticipantType, UtxoType,
};
use simplex::simplicityhl::elements::{
    AssetId, LockTime, OutPoint, Script, Transaction, TxIn, TxOut, Txid, confidential,
};
use sqlx::PgPool;
use uuid::Uuid;

/// Returns a ready-to-use pool with migrations applied and domain tables
/// truncated. Panics (instead of silent-skip) when `DATABASE_URL` is not
/// configured. Silent-skip would mask a completely empty test run in CI.
pub async fn test_pool() -> anyhow::Result<PgPool> {
    let _ = dotenvy::dotenv();

    let database_url = std::env::var("DATABASE_URL")
        .context("DATABASE_URL must be set in the environment or .env for integration tests")?;

    let pool = PgPool::connect(&database_url).await?;
    sqlx::migrate!("./migrations").run(&pool).await?;
    sqlx::query(
        r#"
        TRUNCATE TABLE
            offer_vault_withdrawals,
            offer_vaults,
            offer_repayments,
            offer_participants,
            offer_utxos,
            offers,
            factory_auths,
            factory_utxos,
            factories,
            sync_state,
            indexed_blocks,
            offer_state_snapshots,
            factory_state_snapshots,
            offer_id_reservations
        RESTART IDENTITY CASCADE
        "#,
    )
    .execute(&pool)
    .await?;

    Ok(pool)
}

pub async fn seed_sync_state(pool: &PgPool, last_indexed_height: i64) -> anyhow::Result<()> {
    sqlx::query(
        r#"
        INSERT INTO sync_state (id, last_indexed_height, last_indexed_hash)
        VALUES (1, $1, $2)
        ON CONFLICT (id) DO UPDATE SET
            last_indexed_height = EXCLUDED.last_indexed_height,
            last_indexed_hash = EXCLUDED.last_indexed_hash
        "#,
    )
    .bind(last_indexed_height)
    .bind("test_hash")
    .execute(pool)
    .await?;

    Ok(())
}

/// Produces a deterministic 32-byte blob unique per integer seed. Handy for
/// `created_at_txid` (which has a UNIQUE constraint) when seeding several
/// offers in the same test.
pub fn unique_32_bytes_from_i64(seed: i64) -> Vec<u8> {
    let bytes = seed.to_be_bytes();
    let mut buf = [0_u8; 32];
    buf[..8].copy_from_slice(&bytes);
    buf[8..16].copy_from_slice(&bytes);
    buf.to_vec()
}

/// Produces a deterministic 32-byte blob unique per UUID. Handy for
/// `created_at_txid` (which has a UNIQUE constraint) when seeding several
/// factories in the same test.
pub fn unique_32_bytes_from_uuid(id: Uuid) -> Vec<u8> {
    let mut buf = [0_u8; 32];
    buf[..16].copy_from_slice(id.as_bytes());
    buf[16..].copy_from_slice(id.as_bytes());
    buf.to_vec()
}

pub fn factory_model(id: Uuid, created_at_height: i64, created_at_txid: Vec<u8>) -> FactoryModel {
    FactoryModel {
        id,
        factory_asset_id: vec![10; 32],
        program_script_pubkey: vec![11; 32],
        issuing_utxos_count: 2,
        reissuance_flags: 0,
        current_status: FactoryStatus::Active,
        created_at_height,
        created_at_txid,
    }
}

pub fn offer_model(
    txid_seed: i64,
    issuance_factory_id: Uuid,
    created_at_height: i64,
) -> OfferModel {
    OfferModel {
        id: 0,
        issuance_factory_id,
        collateral_asset_id: vec![1; 32],
        principal_asset_id: vec![2; 32],
        borrower_nft_asset_id: vec![7; 32],
        lender_nft_asset_id: vec![8; 32],
        protocol_fee_keeper_asset_id: vec![5; 32],
        collateral_amount: 1_000,
        principal_amount: 500,
        current_debt: 506,
        collateral_remaining: 1_000,
        interest_rate: 120,
        protocol_fee_rate: 1_000,
        loan_expiration_time: 1_234_567,
        current_status: OfferStatus::Pending,
        updated_at_height: created_at_height,
        created_at_height,
        created_at_txid: unique_32_bytes_from_i64(txid_seed),
    }
}

pub async fn seed_factory_row(pool: &PgPool, factory: &FactoryModel) -> anyhow::Result<()> {
    let mut sql_tx = pool.begin().await?;
    insert_factory(&mut sql_tx, factory).await?;
    if !matches!(factory.current_status, FactoryStatus::Removed) {
        update_factory_status(
            &mut sql_tx,
            factory.id,
            factory.current_status,
            factory.created_at_height as u64,
        )
        .await?;
    }
    sql_tx.commit().await?;
    Ok(())
}

pub async fn seed_offer_row(pool: &PgPool, offer: &mut OfferModel) -> anyhow::Result<i64> {
    let is_open = matches!(
        offer.current_status,
        OfferStatus::Pending | OfferStatus::Active
    );

    if !is_open {
        offer.current_debt = 0;
        offer.collateral_remaining = 0;
    }

    let mut sql_tx = pool.begin().await?;
    let Some(id) = insert_offer(&mut sql_tx, offer).await? else {
        anyhow::bail!("offer with the same created_at_txid already exists");
    };
    offer.id = id;
    if !matches!(offer.current_status, OfferStatus::Pending) {
        let update_height = if offer.updated_at_height > offer.created_at_height {
            offer.updated_at_height
        } else {
            offer.created_at_height + 1
        };
        update_offer_status(
            &mut sql_tx,
            offer.id,
            offer.current_status,
            update_height as u64,
        )
        .await?;
        offer.updated_at_height = update_height;
    }
    sql_tx.commit().await?;
    Ok(id)
}

/// Seeds a pending offer with its unspent pending-offer UTXO at `outpoint_from_offer_id(txid_seed, 0)`.
pub async fn seed_pending_offer(
    pool: &PgPool,
    factory_id: Uuid,
    txid_seed: i64,
    created_at_height: i64,
) -> anyhow::Result<(i64, OutPoint)> {
    let offer_id = seed_offer_row(
        pool,
        &mut offer_model(txid_seed, factory_id, created_at_height),
    )
    .await?;
    let pending_outpoint = outpoint_from_offer_id(txid_seed, 0);
    seed_offer_utxo_row(
        pool,
        &unspent_offer_utxo(
            offer_id,
            pending_outpoint,
            UtxoType::PendingOffer,
            created_at_height,
        ),
    )
    .await?;

    Ok((offer_id, pending_outpoint))
}

pub async fn seed_offer_utxo_row(pool: &PgPool, utxo: &OfferUtxoModel) -> anyhow::Result<()> {
    let mut sql_tx = pool.begin().await?;
    insert_offer_utxo(&mut sql_tx, utxo).await?;
    sql_tx.commit().await?;
    Ok(())
}

pub async fn seed_participant_utxo_row(
    pool: &PgPool,
    participant: &OfferParticipantModel,
) -> anyhow::Result<()> {
    let mut sql_tx = pool.begin().await?;
    insert_participant_utxo(&mut sql_tx, participant).await?;
    sql_tx.commit().await?;
    Ok(())
}

pub fn unspent_offer_utxo(
    offer_id: i64,
    outpoint: OutPoint,
    utxo_type: UtxoType,
    created_at_height: i64,
) -> OfferUtxoModel {
    OfferUtxoModel {
        offer_id,
        txid: outpoint.txid.as_byte_array().to_vec(),
        vout: outpoint.vout as i32,
        utxo_type,
        created_at_height,
        spent_txid: None,
        spent_at_height: None,
    }
}

pub fn spent_offer_utxo(
    offer_id: i64,
    outpoint: OutPoint,
    utxo_type: UtxoType,
    created_at_height: i64,
    spent_at_height: i64,
    spent_txid_byte: u8,
) -> OfferUtxoModel {
    OfferUtxoModel {
        offer_id,
        txid: outpoint.txid.as_byte_array().to_vec(),
        vout: outpoint.vout as i32,
        utxo_type,
        created_at_height,
        spent_txid: Some(vec![spent_txid_byte; 32]),
        spent_at_height: Some(spent_at_height),
    }
}

pub fn unspent_participant(
    offer_id: i64,
    participant_type: ParticipantType,
    outpoint: OutPoint,
    script_pubkey: Vec<u8>,
    created_at_height: i64,
) -> OfferParticipantModel {
    OfferParticipantModel {
        offer_id,
        participant_type,
        script_pubkey,
        txid: outpoint.txid.as_byte_array().to_vec(),
        vout: outpoint.vout as i32,
        created_at_height,
        spent_txid: None,
        spent_at_height: None,
    }
}

pub fn spent_participant(
    offer_id: i64,
    participant_type: ParticipantType,
    outpoint: OutPoint,
    script_pubkey: Vec<u8>,
    created_at_height: i64,
    spent_at_height: i64,
    spent_txid_byte: u8,
) -> OfferParticipantModel {
    OfferParticipantModel {
        offer_id,
        participant_type,
        script_pubkey,
        txid: outpoint.txid.as_byte_array().to_vec(),
        vout: outpoint.vout as i32,
        created_at_height,
        spent_txid: Some(vec![spent_txid_byte; 32]),
        spent_at_height: Some(spent_at_height),
    }
}

pub fn outpoint_with_txid_byte(txid_byte: u8, vout: u32) -> OutPoint {
    OutPoint {
        txid: Txid::from_byte_array([txid_byte; 32]),
        vout,
    }
}

pub fn outpoint_from_offer_id(offer_id: i64, vout: u32) -> OutPoint {
    let mut txid_bytes = [0_u8; 32];
    let seed_bytes = offer_id.to_be_bytes();
    txid_bytes[..8].copy_from_slice(&seed_bytes);
    txid_bytes[8..16].copy_from_slice(&seed_bytes);
    // Perturb first byte so Utxo txid differs from offer's created_at_txid.
    txid_bytes[0] ^= 0x5a;
    OutPoint {
        txid: Txid::from_byte_array(txid_bytes),
        vout,
    }
}

pub fn normal_output() -> TxOut {
    TxOut::default()
}

pub fn null_data_output() -> TxOut {
    TxOut {
        script_pubkey: Script::new_op_return(b"burn"),
        ..Default::default()
    }
}

/// Concrete non-empty, non-OP_RETURN script. `Script::default()` is empty
/// and looks like a malformed output in participant-movement assertions.
pub fn non_op_return_script() -> Script {
    Script::from(vec![0x51_u8]) // OP_1
}

pub fn tx_with_input(spent: OutPoint, outputs: Vec<TxOut>) -> Transaction {
    Transaction {
        version: 2,
        lock_time: LockTime::ZERO,
        input: vec![TxIn {
            previous_output: spent,
            ..Default::default()
        }],
        output: outputs,
    }
}

/// Lending parameters of every offer [`offer_model`] builds: its asset, amount and rate
/// fields don't depend on the seed.
fn seeded_offer_params() -> LendingOfferParameters {
    vault_tracking::offer_lending_params(&offer_model(0, Uuid::nil(), 0))
        .expect("seeded offer has valid lending parameters")
}

/// Accepts the pending offer seeded by [`seed_pending_offer`] at `pending_outpoint`: the
/// active offer and the borrower's principal at the outputs the covenant pins.
pub fn acceptance_tx(pending_outpoint: OutPoint) -> Transaction {
    let params = seeded_offer_params();
    let total_debt = params.offer_parameters.get_total_amount_to_repay();

    tx_with_input(
        pending_outpoint,
        vec![
            vault_tracking::explicit_output(
                params.collateral_asset_id,
                params.offer_parameters.collateral_amount,
                LendingOffer::new_active(params, total_debt).get_script_pubkey(),
            ),
            vault_tracking::explicit_output(
                params.principal_asset_id,
                params.offer_parameters.principal_amount,
                params.get_principal_output_asset_auth().get_script_pubkey(),
            ),
        ],
    )
}

/// Cancels the pending offer seeded by [`seed_pending_offer`] at `pending_outpoint`: both
/// NFT burns at the outputs the covenant pins.
pub fn cancellation_tx(pending_outpoint: OutPoint) -> Transaction {
    let params = seeded_offer_params();

    tx_with_input(
        pending_outpoint,
        vec![
            vault_tracking::op_return_asset(params.lender_nft_asset_id),
            vault_tracking::op_return_asset(params.borrower_nft_asset_id),
            normal_output(),
            normal_output(),
        ],
    )
}

pub fn tx_with_inputs(spent: Vec<OutPoint>, outputs: Vec<TxOut>) -> Transaction {
    Transaction {
        version: 2,
        lock_time: LockTime::ZERO,
        input: spent
            .into_iter()
            .map(|previous_output| TxIn {
                previous_output,
                ..Default::default()
            })
            .collect(),
        output: outputs,
    }
}

pub fn padded_tx_with_inputs(known_inputs: Vec<OutPoint>, outputs: Vec<TxOut>) -> Transaction {
    let mut inputs = known_inputs;
    let mut vout_counter = 1_000_u32;
    while inputs.len() < 7 {
        inputs.push(outpoint_with_txid_byte(0xff, vout_counter));
        vout_counter += 1;
    }
    tx_with_inputs(inputs, outputs)
}

pub mod chain;
pub mod db_state;
pub mod vault_tracking;

pub fn explicit_asset_output(asset_byte: u8, script_pubkey: Script) -> TxOut {
    let mut output = TxOut {
        script_pubkey,
        ..Default::default()
    };
    let asset_id = AssetId::from_byte_array([asset_byte; 32]);
    output.asset = confidential::Asset::Explicit(asset_id);
    output
}
