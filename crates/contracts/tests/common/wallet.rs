#![allow(dead_code)]
use simplex::elements::{
    ElementsNetwork, FinalTransaction, PartialInput, PartialOutput, Utxo, Wallet,
};
use simplex::transaction::NativeSignature;

pub fn get_split_utxo_ft(
    utxo: Utxo,
    amounts: Vec<u64>,
    signer: &Wallet,
    network: ElementsNetwork,
) -> FinalTransaction {
    let utxo_asset_id = utxo.asset().expect("Unknown asset");
    let utxo_amount = utxo.amount().expect("Unknown amount");

    let mut ft = FinalTransaction::new();

    ft.add_input(PartialInput::new(utxo), Some(NativeSignature::Ecdsa));

    let signer_script_pubkey = signer.get_address().script_pubkey();
    let mut total_amount = 0;

    for amount in amounts {
        ft.add_output(PartialOutput::new(
            signer_script_pubkey.clone(),
            amount,
            utxo_asset_id,
        ));
        total_amount += amount;
    }

    assert!(
        total_amount <= utxo_amount,
        "Total amounts after split must be less than the utxo amount"
    );

    if utxo_asset_id != network.policy_asset() && total_amount < utxo_amount {
        ft.add_output(PartialOutput::new(
            signer_script_pubkey.clone(),
            utxo_amount - total_amount,
            utxo_asset_id,
        ));
    }

    ft
}

pub fn split_first_signer_utxo(context: &simplex::elements::TestContext, amounts: Vec<u64>) {
    let signer = context.get_default_wallet();

    let signer_utxos = signer.get_utxos().unwrap();
    let signer_utxo = signer_utxos
        .first()
        .expect("Wallet does not have any utxos");

    let ft = get_split_utxo_ft(signer_utxo.clone(), amounts, signer, *context.get_network());
    signer.broadcast(&ft).unwrap().wait().unwrap();
}
