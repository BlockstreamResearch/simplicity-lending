use sqlx::PgConnection;
use uuid::Uuid;

use simplex::simplicityhl::elements::{OutPoint, Txid};

use crate::{
    db::{DbTx, txid_from_db_bytes},
    models::FactoryIdentity,
};

use crate::{
    indexer::WatchCache,
    models::{FactoryStatus, FactoryUtxoModel},
};

#[tracing::instrument(name = "Loading all active factory UTXOs from DB", skip(db))]
pub async fn load_factory_utxos_cache(db: &mut PgConnection) -> anyhow::Result<WatchCache<Uuid>> {
    let factory_rows = sqlx::query_as!(
        FactoryUtxoModel,
        r#"
        SELECT 
            factory_id,
            txid,
            vout,
            created_at_height,
            spent_txid,
            spent_at_height
        FROM factory_utxos 
        WHERE spent_txid IS NULL
        "#
    )
    .fetch_all(db)
    .await
    .map_err(|e| {
        tracing::error!("Failed to load active factory UTXOs from DB: {e:?}");
        e
    })?;

    let factories_count = factory_rows.len();

    let mut cache = WatchCache::with_capacity(factories_count);

    for rec in factory_rows {
        let outpoint = OutPoint {
            txid: txid_from_db_bytes(&rec.txid)?,
            vout: rec.vout as u32,
        };
        cache.insert(outpoint, rec.factory_id);
    }

    tracing::info!(
        factories = factories_count,
        "Warm-up: Factories WatchCache populated"
    );

    Ok(cache)
}

#[tracing::instrument(
    name = "Marking factory Utxo as spent in DB",
    skip(sql_tx, outpoint, block_height, txid),
    fields(
        spent_txid = %txid,
        txid = %outpoint.txid,
        vout = %outpoint.vout
    )
)]
pub async fn spend_factory_utxo(
    sql_tx: &mut DbTx<'_>,
    outpoint: &OutPoint,
    block_height: u64,
    txid: Txid,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        r#"
        UPDATE factory_utxos SET spent_txid = $1, spent_at_height = $2 WHERE txid = $3 AND vout = $4
        "#,
        txid.as_byte_array(),
        block_height as i64,
        outpoint.txid.as_byte_array(),
        outpoint.vout as i32
    )
    .execute(&mut **sql_tx)
    .await
    .map_err(|e| {
        tracing::error!("Failed to mark factory Utxo as spent: {e:?}");
        e
    })?;

    Ok(())
}

/// Saves the factory's state before its first in-place update in the block, so the block
/// can be rolled back. Every in-place `UPDATE factories` must call it first.
async fn snapshot_factory_state(
    sql_tx: &mut DbTx<'_>,
    factory_id: Uuid,
    block_height: u64,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        r#"
        INSERT INTO factory_state_snapshots (height, factory_id, current_status)
        SELECT $1, id, current_status
        FROM factories
        WHERE id = $2
        ON CONFLICT (height, factory_id) DO NOTHING
        "#,
        block_height as i64,
        factory_id,
    )
    .execute(&mut **sql_tx)
    .await
    .map_err(|e| {
        tracing::error!("Failed to snapshot factory state: {e:?}");
        e
    })?;

    Ok(())
}

#[tracing::instrument(
    name = "Updating factory status in DB",
    skip(sql_tx),
    fields(factory_id = %factory_id, status = ?new_status, block_height = %block_height)
)]
pub async fn update_factory_status(
    sql_tx: &mut DbTx<'_>,
    factory_id: Uuid,
    new_status: FactoryStatus,
    block_height: u64,
) -> Result<(), sqlx::Error> {
    snapshot_factory_state(sql_tx, factory_id, block_height).await?;

    sqlx::query!(
        r#"
        UPDATE factories SET current_status = $1 WHERE id = $2
        "#,
        new_status as FactoryStatus,
        factory_id,
    )
    .execute(&mut **sql_tx)
    .await
    .map_err(|e| {
        tracing::error!("Failed to update factory status: {e:?}");
        e
    })?;

    Ok(())
}

#[tracing::instrument(
    name = "Inserting factory Utxo into DB",
    skip(sql_tx, factory_utxo),
    fields(factory_id = %factory_utxo.factory_id, txid = %hex::encode(&factory_utxo.txid), vout = %factory_utxo.vout)
)]
pub async fn insert_factory_utxo(
    sql_tx: &mut DbTx<'_>,
    factory_utxo: &FactoryUtxoModel,
) -> anyhow::Result<()> {
    sqlx::query!(
        r#"
        INSERT INTO factory_utxos (
            factory_id, txid, vout, created_at_height, spent_txid, spent_at_height
        ) VALUES ($1, $2, $3, $4, $5, $6)
        "#,
        factory_utxo.factory_id,
        factory_utxo.txid,
        factory_utxo.vout,
        factory_utxo.created_at_height,
        factory_utxo.spent_txid,
        factory_utxo.spent_at_height,
    )
    .execute(&mut **sql_tx)
    .await
    .map_err(|e| {
        tracing::error!("Failed to insert factory UXTO to the DB: {e:?}");
        e
    })?;

    Ok(())
}

#[tracing::instrument(
    name = "Getting factory identity from DB",
    skip(sql_tx),
    fields(%factory_id)
)]
pub async fn get_factory_identity(
    sql_tx: &mut DbTx<'_>,
    factory_id: Uuid,
) -> Result<FactoryIdentity, sqlx::Error> {
    let factory_row = sqlx::query_as!(
        FactoryIdentity,
        r#"
        SELECT
            factory_asset_id,
            program_script_pubkey,
            issuing_utxos_count,
            reissuance_flags
        FROM factories
        WHERE id = $1
        "#,
        factory_id
    )
    .fetch_one(&mut **sql_tx)
    .await
    .map_err(|e| {
        tracing::error!("Failed to get factory identity: {e:?}");
        e
    })?;

    Ok(FactoryIdentity {
        factory_asset_id: factory_row.factory_asset_id,
        program_script_pubkey: factory_row.program_script_pubkey,
        issuing_utxos_count: factory_row.issuing_utxos_count,
        reissuance_flags: factory_row.reissuance_flags,
    })
}
