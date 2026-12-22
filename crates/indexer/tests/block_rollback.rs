mod common;

use std::time::Duration;

use common::db_state::{
    assert_block_rolls_back, assert_rollback_restores, block_hash, block_processor,
    dump_indexer_state, dumped_tables, finish_block, index_block,
};
use common::vault_tracking::{
    FIRST_PARTIAL_AMOUNT, SECOND_PARTIAL_AMOUNT, TRACKABLE_REPAYMENT_HEIGHT,
    apply_repayment_to_offer, build_first_partial_repayment_tx, build_full_repayment_tx,
    build_lender_vault_withdraw_all_tx, build_lender_vault_withdraw_on_liquidation_tx,
    build_second_partial_repayment_tx, build_vault_withdraw_part_tx, fetch_active_vault_rows,
    offer_lending_params, seed_trackable_active_offer, vault_of_type,
};
use common::{
    acceptance_tx, cancellation_tx, explicit_asset_output, non_op_return_script, offer_model,
    outpoint_from_offer_id, outpoint_with_txid_byte, seed_participant_utxo_row, seed_pending_offer,
    tx_with_input, unspent_offer_utxo, unspent_participant,
};
use lending_indexer::events::{INDEXER_EVENTS_CHANNEL, IndexerEvent};
use lending_indexer::indexer::{
    ChainBlock, RollbackError, get_last_indexed_block, insert_offer, insert_offer_utxo,
    insert_participant_utxo,
};
use lending_indexer::models::{OfferModel, ParticipantType, UtxoType, VaultType};
use simplex::simplicityhl::elements::{OutPoint, Txid};
use sqlx::{PgPool, postgres::PgListener};

/// Parent of the rolled back block; setup transactions are indexed here.
const PARENT: u64 = TRACKABLE_REPAYMENT_HEIGHT;
/// The block that is indexed and rolled back.
const BLOCK: u64 = PARENT + 1;
const SEED_HEIGHT: i64 = 100;

#[sqlx::test]
async fn offer_acceptance_rolls_back(pool: PgPool) -> anyhow::Result<()> {
    let (_, pending_outpoint) = seed_pending_offer(&pool, 1, SEED_HEIGHT).await?;
    let mut processor = block_processor(&pool).await?;
    index_block(&mut processor, PARENT, &[]).await?;

    assert_block_rolls_back(
        &pool,
        &mut processor,
        BLOCK,
        &[acceptance_tx(pending_outpoint)],
    )
    .await
}

#[sqlx::test]
async fn offer_cancellation_rolls_back(pool: PgPool) -> anyhow::Result<()> {
    let (_, pending_outpoint) = seed_pending_offer(&pool, 1, SEED_HEIGHT).await?;
    let mut processor = block_processor(&pool).await?;
    index_block(&mut processor, PARENT, &[]).await?;

    assert_block_rolls_back(
        &pool,
        &mut processor,
        BLOCK,
        &[cancellation_tx(pending_outpoint)],
    )
    .await
}

#[sqlx::test]
async fn participant_nft_move_rolls_back(pool: PgPool) -> anyhow::Result<()> {
    let (offer_id, _) = seed_pending_offer(&pool, 1, SEED_HEIGHT).await?;
    let borrower_outpoint = outpoint_with_txid_byte(0x31, 0);
    seed_participant_utxo_row(
        &pool,
        &unspent_participant(
            offer_id,
            ParticipantType::Borrower,
            borrower_outpoint,
            vec![0x51],
            SEED_HEIGHT,
        ),
    )
    .await?;
    let mut processor = block_processor(&pool).await?;
    index_block(&mut processor, PARENT, &[]).await?;

    // The borrower NFT (asset `[7; 32]`) moves to a new owner.
    let transfer = tx_with_input(
        borrower_outpoint,
        vec![explicit_asset_output(7, non_op_return_script())],
    );

    assert_block_rolls_back(&pool, &mut processor, BLOCK, &[transfer]).await
}

#[sqlx::test]
async fn first_partial_repayment_rolls_back(pool: PgPool) -> anyhow::Result<()> {
    let (_, active_outpoint, offer) = seed_trackable_active_offer(&pool, 1, SEED_HEIGHT).await?;
    let mut processor = block_processor(&pool).await?;
    index_block(&mut processor, PARENT, &[]).await?;

    let (repayment, _) =
        build_first_partial_repayment_tx(active_outpoint, &offer, FIRST_PARTIAL_AMOUNT)?;

    assert_block_rolls_back(&pool, &mut processor, BLOCK, &[repayment]).await
}

#[sqlx::test]
async fn second_partial_repayment_rolls_back(pool: PgPool) -> anyhow::Result<()> {
    let (_, active_outpoint, mut offer) =
        seed_trackable_active_offer(&pool, 1, SEED_HEIGHT).await?;
    let mut processor = block_processor(&pool).await?;

    let (first, debt_after_first) =
        build_first_partial_repayment_tx(active_outpoint, &offer, FIRST_PARTIAL_AMOUNT)?;
    let first_txid = first.txid();
    index_block(&mut processor, PARENT, &[first]).await?;

    apply_repayment_to_offer(&mut offer, FIRST_PARTIAL_AMOUNT)?;
    let second = build_second_partial_repayment_tx(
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

    // The spent vaults and their continuing outputs share the partial unique index on
    // unspent vaults, so this also covers the rollback order.
    assert_block_rolls_back(&pool, &mut processor, BLOCK, &[second]).await
}

#[sqlx::test]
async fn full_repayment_rolls_back(pool: PgPool) -> anyhow::Result<()> {
    let (_, active_outpoint, offer) = seed_trackable_active_offer(&pool, 1, SEED_HEIGHT).await?;
    let mut processor = block_processor(&pool).await?;
    index_block(&mut processor, PARENT, &[]).await?;

    let repayment = build_full_repayment_tx(active_outpoint, &offer)?;

    assert_block_rolls_back(&pool, &mut processor, BLOCK, &[repayment]).await
}

#[sqlx::test]
async fn liquidation_rolls_back(pool: PgPool) -> anyhow::Result<()> {
    let (offer_id, active_outpoint, offer) =
        seed_trackable_active_offer(&pool, 1, SEED_HEIGHT).await?;
    let mut processor = block_processor(&pool).await?;

    let (repayment, _) =
        build_first_partial_repayment_tx(active_outpoint, &offer, FIRST_PARTIAL_AMOUNT)?;
    let repayment_txid = repayment.txid();
    index_block(&mut processor, PARENT, &[repayment]).await?;

    let vaults = fetch_active_vault_rows(&pool, offer_id).await?;
    let lender_vault = vault_of_type(&vaults, VaultType::Lender);
    let liquidation = build_lender_vault_withdraw_on_liquidation_tx(
        vec![
            OutPoint {
                txid: repayment_txid,
                vout: 1,
            },
            OutPoint {
                txid: repayment_txid,
                vout: lender_vault.vout as u32,
            },
        ],
        &offer,
        lender_vault.amount as u64,
    )?;

    assert_block_rolls_back(&pool, &mut processor, BLOCK, &[liquidation]).await
}

#[sqlx::test]
async fn vault_withdraw_part_rolls_back(pool: PgPool) -> anyhow::Result<()> {
    let (offer_id, active_outpoint, offer) =
        seed_trackable_active_offer(&pool, 1, SEED_HEIGHT).await?;
    let mut processor = block_processor(&pool).await?;

    let (repayment, _) =
        build_first_partial_repayment_tx(active_outpoint, &offer, FIRST_PARTIAL_AMOUNT)?;
    let repayment_txid = repayment.txid();
    index_block(&mut processor, PARENT, &[repayment]).await?;

    let vaults = fetch_active_vault_rows(&pool, offer_id).await?;
    let lender_vault = vault_of_type(&vaults, VaultType::Lender);
    let withdrawal = build_vault_withdraw_part_tx(
        OutPoint {
            txid: repayment_txid,
            vout: lender_vault.vout as u32,
        },
        &offer,
        VaultType::Lender,
        lender_vault.already_supplied as u64,
        lender_vault.amount as u64,
        lender_vault.amount as u64 / 2,
    )?;

    assert_block_rolls_back(&pool, &mut processor, BLOCK, &[withdrawal]).await
}

fn lender_claim_tx(
    repayment_txid: Txid,
    offer: &OfferModel,
) -> anyhow::Result<simplex::simplicityhl::elements::Transaction> {
    let params = offer_lending_params(offer)?;
    let lender_amount = params.offer_parameters.get_total_amount_to_repay()
        - params.offer_parameters.get_total_protocol_fee();

    build_lender_vault_withdraw_all_tx(
        OutPoint {
            txid: repayment_txid,
            vout: 1,
        },
        offer,
        lender_amount,
    )
}

#[sqlx::test]
async fn lender_claim_rolls_back(pool: PgPool) -> anyhow::Result<()> {
    let (_, active_outpoint, offer) = seed_trackable_active_offer(&pool, 1, SEED_HEIGHT).await?;
    let mut processor = block_processor(&pool).await?;

    let repayment = build_full_repayment_tx(active_outpoint, &offer)?;
    let claim = lender_claim_tx(repayment.txid(), &offer)?;
    index_block(&mut processor, PARENT, &[repayment]).await?;

    assert_block_rolls_back(&pool, &mut processor, BLOCK, &[claim]).await
}

#[sqlx::test]
async fn repayment_and_claim_in_one_block_roll_back(pool: PgPool) -> anyhow::Result<()> {
    let (_, active_outpoint, offer) = seed_trackable_active_offer(&pool, 1, SEED_HEIGHT).await?;
    let mut processor = block_processor(&pool).await?;
    index_block(&mut processor, PARENT, &[]).await?;

    // The offer changes status twice and the lender vault is created and spent in the block.
    let repayment = build_full_repayment_tx(active_outpoint, &offer)?;
    let claim = lender_claim_tx(repayment.txid(), &offer)?;

    assert_block_rolls_back(&pool, &mut processor, BLOCK, &[repayment, claim]).await
}

#[sqlx::test]
async fn entities_created_in_the_block_are_removed(pool: PgPool) -> anyhow::Result<()> {
    let mut processor = block_processor(&pool).await?;
    index_block(&mut processor, PARENT, &[]).await?;
    let before = dump_indexer_state(&pool).await?;

    let mut offer = offer_model(1, BLOCK as i64);
    let mut sql_tx = pool.begin().await?;

    offer.id = insert_offer(&mut sql_tx, &offer)
        .await?
        .expect("offer inserted");
    insert_offer_utxo(
        &mut sql_tx,
        &unspent_offer_utxo(
            offer.id,
            outpoint_from_offer_id(1, 0),
            UtxoType::PendingOffer,
            BLOCK as i64,
        ),
    )
    .await?;
    insert_participant_utxo(
        &mut sql_tx,
        &unspent_participant(
            offer.id,
            ParticipantType::Borrower,
            outpoint_from_offer_id(1, 1),
            vec![0x51],
            BLOCK as i64,
        ),
    )
    .await?;
    finish_block(&mut sql_tx, BLOCK).await?;
    sql_tx.commit().await?;

    assert_rollback_restores(&pool, &mut processor, BLOCK, &before).await?;

    let reservations: Vec<(Vec<u8>, i64)> =
        sqlx::query_as("SELECT created_at_txid, offer_id FROM offer_id_reservations")
            .fetch_all(&pool)
            .await?;
    assert_eq!(reservations, vec![(offer.created_at_txid, offer.id)]);

    Ok(())
}

#[sqlx::test]
async fn rollback_makes_the_parent_the_last_block_and_notifies(pool: PgPool) -> anyhow::Result<()> {
    let mut processor = block_processor(&pool).await?;
    index_block(&mut processor, PARENT, &[]).await?;
    index_block(&mut processor, BLOCK, &[]).await?;

    let mut listener = PgListener::connect_with(&pool).await?;
    listener.listen(INDEXER_EVENTS_CHANNEL).await?;

    assert_eq!(processor.rollback_block(BLOCK).await?, block_hash(PARENT));

    let (height, hash): (i64, String) = sqlx::query_as(
        "SELECT last_indexed_height, last_indexed_hash FROM sync_state WHERE id = 1",
    )
    .fetch_one(&pool)
    .await?;
    assert_eq!((height as u64, hash), (PARENT, block_hash(PARENT)));

    let notification = tokio::time::timeout(Duration::from_secs(5), listener.recv()).await??;
    let event: IndexerEvent = serde_json::from_str(notification.payload())?;
    assert_eq!(
        event,
        IndexerEvent::BlockReverted {
            height: BLOCK,
            hash: block_hash(BLOCK),
        }
    );

    Ok(())
}

#[sqlx::test]
async fn replacement_is_rolled_back_and_indexed_in_one_commit(pool: PgPool) -> anyhow::Result<()> {
    let mut processor = block_processor(&pool).await?;
    index_block(&mut processor, PARENT, &[]).await?;
    index_block(&mut processor, BLOCK, &[]).await?;

    let mut listener = PgListener::connect_with(&pool).await?;
    listener.listen(INDEXER_EVENTS_CHANNEL).await?;

    processor
        .replace_block(
            ChainBlock {
                height: BLOCK,
                hash: "replacement".to_owned(),
                txs: vec![],
            },
            &block_hash(PARENT),
        )
        .await?;

    assert_eq!(
        get_last_indexed_block(&pool)
            .await?
            .map(|block| (block.height, block.hash)),
        Some((BLOCK as i64, "replacement".to_owned()))
    );

    let mut events = Vec::new();
    for _ in 0..2 {
        let notification = tokio::time::timeout(Duration::from_secs(5), listener.recv()).await??;
        events.push(serde_json::from_str::<IndexerEvent>(
            notification.payload(),
        )?);
    }
    assert_eq!(
        events,
        vec![
            IndexerEvent::BlockReverted {
                height: BLOCK,
                hash: block_hash(BLOCK),
            },
            IndexerEvent::BlockIndexed { height: BLOCK },
        ]
    );

    Ok(())
}

#[sqlx::test]
async fn replacement_on_another_parent_changes_nothing(pool: PgPool) -> anyhow::Result<()> {
    let mut processor = block_processor(&pool).await?;
    index_block(&mut processor, PARENT, &[]).await?;
    index_block(&mut processor, BLOCK, &[]).await?;
    let before = dump_indexer_state(&pool).await?;

    let error = processor
        .replace_block(
            ChainBlock {
                height: BLOCK,
                hash: "replacement".to_owned(),
                txs: vec![],
            },
            "another parent",
        )
        .await
        .expect_err("a replacement on another parent must be refused");

    assert!(
        matches!(
            error.downcast_ref::<RollbackError>(),
            Some(RollbackError::DeepReorg { height: BLOCK })
        ),
        "{error:#}"
    );
    assert_eq!(dump_indexer_state(&pool).await?, before);

    Ok(())
}

#[sqlx::test]
async fn rollback_refuses_a_block_that_is_not_the_last(pool: PgPool) -> anyhow::Result<()> {
    let mut processor = block_processor(&pool).await?;
    index_block(&mut processor, PARENT, &[]).await?;
    index_block(&mut processor, BLOCK, &[]).await?;
    let before = dump_indexer_state(&pool).await?;

    let result = processor.rollback_block(PARENT).await;

    assert!(matches!(
        result,
        Err(RollbackError::NotLastBlock {
            height: PARENT,
            last: Some(BLOCK)
        })
    ));
    assert_eq!(dump_indexer_state(&pool).await?, before);

    Ok(())
}

#[sqlx::test]
async fn rollback_refuses_without_history(pool: PgPool) -> anyhow::Result<()> {
    let processor = block_processor(&pool).await?;

    let result = processor.rollback_block(BLOCK).await;

    assert!(matches!(
        result,
        Err(RollbackError::NotLastBlock {
            height: BLOCK,
            last: None
        })
    ));

    Ok(())
}

#[sqlx::test]
async fn rollback_refuses_a_block_without_undo_data(pool: PgPool) -> anyhow::Result<()> {
    let processor = block_processor(&pool).await?;
    sqlx::query(
        "INSERT INTO indexed_blocks (height, hash, revertible) VALUES ($1, 'a', true), ($2, 'b', false)",
    )
    .bind(PARENT as i64)
    .bind(BLOCK as i64)
    .execute(&pool)
    .await?;
    let before = dump_indexer_state(&pool).await?;

    let result = processor.rollback_block(BLOCK).await;

    assert!(matches!(
        result,
        Err(RollbackError::NotRevertible { height: BLOCK })
    ));
    assert_eq!(dump_indexer_state(&pool).await?, before);

    Ok(())
}

#[sqlx::test]
async fn rollback_refuses_a_block_without_parent(pool: PgPool) -> anyhow::Result<()> {
    let mut processor = block_processor(&pool).await?;
    index_block(&mut processor, BLOCK, &[]).await?;
    let before = dump_indexer_state(&pool).await?;

    let result = processor.rollback_block(BLOCK).await;

    assert!(matches!(
        result,
        Err(RollbackError::MissingParent { height: BLOCK })
    ));
    assert_eq!(dump_indexer_state(&pool).await?, before);

    Ok(())
}

/// Tables that hold indexer state but are left out of [`dump_indexer_state`], and why.
const UNDUMPED_TABLES: &[&str] = &[
    // Rollback adds rows to it on purpose, so the state after a rollback differs from the
    // state before the block; its own tests cover it.
    "offer_id_reservations",
];

/// Every column holding a block height, grouped by how `rollback_block` reverts it. A
/// migration that adds one must make the rollback revert it before listing it here.
const HEIGHT_COLUMNS: &[(&str, &str)] = &[
    // Rows created in the block are deleted.
    ("offers", "created_at_height"),
    ("offer_utxos", "created_at_height"),
    ("offer_participants", "created_at_height"),
    ("offer_vaults", "created_at_height"),
    ("offer_repayments", "height"),
    ("offer_vault_withdrawals", "height"),
    // Spends recorded in the block are cleared.
    ("offer_utxos", "spent_at_height"),
    ("offer_participants", "spent_at_height"),
    ("offer_vaults", "spent_at_height"),
    // Updated in place; restored from the state snapshots.
    ("offers", "updated_at_height"),
    // Written once with the row, which is deleted with its creation block.
    ("offer_vaults", "updated_at_height"),
    // Rollback bookkeeping.
    ("sync_state", "last_indexed_height"),
    ("indexed_blocks", "height"),
    ("offer_state_snapshots", "height"),
    ("offer_state_snapshots", "updated_at_height"),
];

#[sqlx::test]
async fn every_table_is_compared_by_the_rollback_tests(pool: PgPool) -> anyhow::Result<()> {
    let mut tables: Vec<String> = sqlx::query_scalar(
        r#"
        SELECT table_name::TEXT FROM information_schema.tables
        WHERE table_schema = 'public' AND table_type = 'BASE TABLE'
          AND table_name <> '_sqlx_migrations'
        "#,
    )
    .fetch_all(&pool)
    .await?;
    tables.sort();

    let mut expected: Vec<String> = dumped_tables()
        .chain(UNDUMPED_TABLES.iter().copied())
        .map(str::to_owned)
        .collect();
    expected.sort();

    assert_eq!(
        tables, expected,
        "a new table must be dumped by `dump_indexer_state`, so the rollback tests compare it"
    );

    Ok(())
}

#[sqlx::test]
async fn every_height_column_is_reverted_by_the_rollback(pool: PgPool) -> anyhow::Result<()> {
    let mut columns: Vec<(String, String)> = sqlx::query_as(
        r#"
        SELECT c.table_name::TEXT, c.column_name::TEXT
        FROM information_schema.columns c
        JOIN information_schema.tables t
          ON t.table_schema = c.table_schema AND t.table_name = c.table_name
        WHERE c.table_schema = 'public' AND t.table_type = 'BASE TABLE'
          AND c.column_name LIKE '%height%'
        "#,
    )
    .fetch_all(&pool)
    .await?;
    columns.sort();

    let mut expected: Vec<(String, String)> = HEIGHT_COLUMNS
        .iter()
        .map(|(table, column)| ((*table).to_owned(), (*column).to_owned()))
        .collect();
    expected.sort();

    assert_eq!(
        columns, expected,
        "a new height column must be reverted by `rollback_block` and listed in HEIGHT_COLUMNS"
    );

    Ok(())
}
