use lending_contracts::programs::program::{MetadataProgram, SimplexProgram};
use lending_contracts::utils::op_return_payload;
use simplex::simplicityhl::elements::Txid;

use lending_contracts::programs::lending::{LendingOffer, LendingOfferParameters, OfferParameters};

use super::common::wallet::split_first_signer_utxo;
use super::setup::setup_pending_offer;

fn default_pending_offer_setup(
    context: &simplex::elements::TestContext,
) -> anyhow::Result<(Txid, LendingOffer, LendingOfferParameters)> {
    let provider = context.get_default_provider();

    split_first_signer_utxo(context, vec![5000, 10000]);

    let principal_asset_amount = 20000;
    let current_height = provider.fetch_tip_height()?;

    let offer_parameters = OfferParameters {
        collateral_amount: 3000,
        principal_amount: 10000,
        loan_expiration_time: current_height + 60,
        principal_interest_rate: 1000,
        protocol_fee_rate: 1_000,
    };

    setup_pending_offer(context, offer_parameters, principal_asset_amount)
}

#[simplex::test]
fn creates_pending_offer_with_creation_metadata(
    context: simplex::elements::TestContext,
) -> anyhow::Result<()> {
    let provider = context.get_default_provider();
    let (lending_offer_creation_txid, _, lending_offer_parameters) =
        default_pending_offer_setup(&context)?;

    let lending_offer_creation_tx = provider.fetch_transaction(&lending_offer_creation_txid)?;
    let op_return_data = op_return_payload(&lending_offer_creation_tx.output[2].script_pubkey)
        .unwrap()
        .to_vec();

    assert!(lending_offer_creation_tx.output[2].is_null_data());
    assert_eq!(op_return_data.len(), 52);
    assert_eq!(
        &op_return_data[0..4],
        LendingOffer::get_program_id().as_slice()
    );
    assert_eq!(
        &op_return_data[4..36],
        lending_offer_parameters
            .principal_asset_id
            .to_byte_array()
            .as_slice()
    );
    assert_eq!(
        &op_return_data[36..44],
        lending_offer_parameters
            .offer_parameters
            .principal_amount
            .to_le_bytes()
            .to_vec(),
    );
    assert_eq!(
        &op_return_data[44..48],
        lending_offer_parameters
            .offer_parameters
            .loan_expiration_time
            .to_le_bytes()
            .to_vec(),
    );
    assert_eq!(
        &op_return_data[48..50],
        lending_offer_parameters
            .offer_parameters
            .principal_interest_rate
            .to_le_bytes()
            .to_vec(),
    );
    assert_eq!(
        &op_return_data[50..52],
        lending_offer_parameters
            .offer_parameters
            .protocol_fee_rate
            .to_le_bytes()
            .to_vec(),
    );

    Ok(())
}

#[simplex::test]
fn decodes_pending_offer_creation_metadata(
    context: simplex::elements::TestContext,
) -> anyhow::Result<()> {
    let provider = context.get_default_provider();
    let (lending_offer_creation_txid, _, lending_offer_parameters) =
        default_pending_offer_setup(&context)?;

    let lending_offer_creation_tx = provider.fetch_transaction(&lending_offer_creation_txid)?;

    let op_return_data = op_return_payload(&lending_offer_creation_tx.output[2].script_pubkey)
        .unwrap()
        .to_vec();
    let decoded_metadata = LendingOffer::decode_metadata_op_return(op_return_data)?;

    assert_eq!(decoded_metadata.program_id, LendingOffer::get_program_id());
    assert_eq!(
        decoded_metadata.principal_asset_id,
        lending_offer_parameters.principal_asset_id
    );
    assert_eq!(
        decoded_metadata.principal_amount,
        lending_offer_parameters.offer_parameters.principal_amount
    );
    assert_eq!(
        decoded_metadata.loan_expiration_time,
        lending_offer_parameters
            .offer_parameters
            .loan_expiration_time
    );
    assert_eq!(
        decoded_metadata.principal_interest_rate,
        lending_offer_parameters
            .offer_parameters
            .principal_interest_rate
    );
    assert_eq!(
        decoded_metadata.protocol_fee_rate,
        lending_offer_parameters.offer_parameters.protocol_fee_rate
    );

    Ok(())
}

#[simplex::test]
fn parses_the_offer_from_its_creation_transaction(
    context: simplex::elements::TestContext,
) -> anyhow::Result<()> {
    let provider = context.get_default_provider();
    let (creation_txid, _, offer_parameters) = default_pending_offer_setup(&context)?;

    let creation = LendingOffer::try_from_tx(
        &provider.fetch_transaction(&creation_txid)?,
        offer_parameters.protocol_fee_keeper_asset_id,
        *context.get_network(),
    )?;

    assert_eq!(*creation.offer.get_parameters(), offer_parameters);
    assert_eq!(creation.borrower_nft_vout, 0);
    assert_eq!(creation.lender_nft_vout, 1);
    assert_eq!(creation.pending_offer_vout, 3);

    Ok(())
}
