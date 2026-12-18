use simplex::elements::{
    FinalTransaction, IssuanceInput, PartialInput, PartialOutput, Utxo, Wallet,
};
use simplex::simplicityhl::elements::{AssetId, OutPoint, Txid};
use simplex::transaction::NativeSignature;

use lending_contracts::programs::issuance_factory::{IssuanceFactory, IssuanceFactoryParameters};
use lending_contracts::programs::lending::{LendingOffer, LendingOfferParameters, OfferParameters};
use lending_contracts::programs::program::SimplexProgram;
use lending_contracts::utils::get_random_seed;

use super::common::issuance::issue_asset;

pub(super) fn setup_issuance_factory(
    context: &simplex::elements::TestContext,
) -> anyhow::Result<IssuanceFactory> {
    let signer = context.get_default_wallet();

    let signer_policy_utxo =
        signer.get_utxos_asset(context.get_network().policy_asset())?[0].clone();

    let issuance_factory_parameters = IssuanceFactoryParameters {
        issuing_utxos_count: 2,
        reissuance_flags: 0,
        network: *context.get_network(),
    };
    let issuance_factory = IssuanceFactory::new(issuance_factory_parameters);

    let mut ft = FinalTransaction::new();

    let issuance_factory_entropy = get_random_seed();
    let issuance_factory_asset_amount = 2;

    let issuance_details = ft.add_issuance_input(
        PartialInput::new(signer_policy_utxo),
        IssuanceInput::new_issuance(issuance_factory_asset_amount, 0, issuance_factory_entropy),
        Some(NativeSignature::Ecdsa),
    );

    ft.add_output(PartialOutput::new(
        signer.get_address().script_pubkey(),
        1,
        issuance_details.asset_id,
    ));

    issuance_factory.attach_creation(&mut ft, issuance_details.asset_id, 1);

    signer.broadcast(&ft)?.wait()?;

    Ok(issuance_factory)
}

pub(super) fn fund_lender(
    context: &simplex::elements::TestContext,
    lender: &Wallet,
    principal_asset_id: AssetId,
    principal_to_send: u64,
) -> anyhow::Result<()> {
    let signer = context.get_default_wallet();

    let principal_utxo = signer.get_utxos_asset(principal_asset_id)?[0].clone();
    let policy_utxo = signer.get_utxos_asset(context.get_network().policy_asset())?[0].clone();

    let principal_utxo_amount = principal_utxo.amount()?;
    let policy_amount_to_send = policy_utxo.amount()? / 2;

    let mut ft = FinalTransaction::new();

    ft.add_input(
        PartialInput::new(principal_utxo),
        Some(NativeSignature::Ecdsa),
    );
    ft.add_input(PartialInput::new(policy_utxo), Some(NativeSignature::Ecdsa));

    ft.add_output(PartialOutput::new(
        lender.get_address().script_pubkey(),
        principal_to_send,
        principal_asset_id,
    ));
    ft.add_output(PartialOutput::new(
        lender.get_address().script_pubkey(),
        policy_amount_to_send,
        context.get_network().policy_asset(),
    ));

    if principal_utxo_amount > principal_to_send {
        ft.add_output(PartialOutput::new(
            signer.get_address().script_pubkey(),
            principal_utxo_amount - principal_to_send,
            principal_asset_id,
        ));
    }

    signer.broadcast(&ft)?.wait()?;

    Ok(())
}

pub(super) fn make_confidential(signer: &Wallet, asset_utxo: Utxo) -> anyhow::Result<()> {
    let mut ft = FinalTransaction::new();

    ft.add_output(
        PartialOutput::new(
            signer.get_confidential_address().script_pubkey(),
            asset_utxo.amount()?,
            asset_utxo.asset()?,
        )
        .with_blinding_key(signer.get_blinding_public_key()),
    );
    ft.add_input(PartialInput::new(asset_utxo), Some(NativeSignature::Ecdsa));

    signer.broadcast(&ft)?.wait()?;

    Ok(())
}

pub(super) fn setup_pending_offer(
    context: &simplex::elements::TestContext,
    offer_parameters: OfferParameters,
    factory: IssuanceFactory,
    total_principal_amount: u64,
) -> anyhow::Result<(Txid, LendingOffer, LendingOfferParameters)> {
    let provider = context.get_default_provider();
    let signer = context.get_default_wallet();

    let protocol_fee_keeper_asset_id = issue_asset(context, 1)?;
    let principal_asset_id = issue_asset(context, total_principal_amount)?;

    let collateral_asset_id = context.get_network().policy_asset();

    let collateral_utxo = signer.get_utxos_filter(
        &|utxo| {
            utxo.explicit_asset() == collateral_asset_id
                && utxo.explicit_amount() >= offer_parameters.collateral_amount
        },
        &|_| true,
    )?[0]
        .clone();

    let issuance_factory_utxo =
        provider.fetch_scripthash_utxos(&factory.get_script_pubkey())?[0].clone();
    let issuance_factory_asset_id = issuance_factory_utxo.explicit_asset();

    let factory_auth_nft_utxo = signer.get_utxos_asset(issuance_factory_asset_id)?[0].clone();

    // TODO: Use hash from the offer_parameters as asset_entropy
    let nfts_entropy = get_random_seed();

    let mut ft = FinalTransaction::new();

    ft.add_input(
        PartialInput::new(factory_auth_nft_utxo),
        Some(NativeSignature::Ecdsa),
    );
    ft.add_output(PartialOutput::new(
        signer.get_address().script_pubkey(),
        1,
        issuance_factory_asset_id,
    ));

    let borrower_nft_issuance_details = factory.attach_assets_issuance(
        &mut ft,
        issuance_factory_utxo,
        IssuanceInput::new_issuance(1, 0, nfts_entropy),
    );
    let lender_nft_issuance_details = ft.add_issuance_input(
        PartialInput::new(collateral_utxo),
        IssuanceInput::new_issuance(1, 0, nfts_entropy),
        Some(NativeSignature::Ecdsa),
    );

    let lending_offer_parameters = LendingOfferParameters {
        collateral_asset_id,
        principal_asset_id,
        borrower_nft_asset_id: borrower_nft_issuance_details.asset_id,
        lender_nft_asset_id: lender_nft_issuance_details.asset_id,
        protocol_fee_keeper_asset_id,
        offer_parameters,
        network: *context.get_network(),
    };

    ft.add_output(PartialOutput::new(
        signer.get_address().script_pubkey(),
        1,
        borrower_nft_issuance_details.asset_id,
    ));

    let pending_offer = LendingOffer::new_pending(lending_offer_parameters);

    pending_offer.attach_creation(&mut ft);

    let receipt = signer.broadcast(&ft)?;

    receipt.wait()?;

    let pending_offer_parameters = *pending_offer.get_parameters();

    Ok((receipt.txid(), pending_offer, pending_offer_parameters))
}

pub(super) fn accept_pending_offer(
    context: &simplex::elements::TestContext,
    pending_offer: &mut LendingOffer,
    pending_offer_creation_txid: Txid,
    lender: &Wallet,
) -> anyhow::Result<Txid> {
    let pending_offer_parameters = *pending_offer.get_parameters();

    let (pending_offer_utxo, lender_nft_utxo) =
        get_pending_offer_utxos(context, pending_offer, pending_offer_creation_txid)?;

    let mut ft = FinalTransaction::new();

    pending_offer.attach_acceptance(&mut ft, pending_offer_utxo, lender_nft_utxo);

    let lender_principal_utxo = lender.get_utxos_filter(
        &|utxo| {
            utxo.explicit_asset() == pending_offer_parameters.principal_asset_id
                && utxo.explicit_amount()
                    >= pending_offer_parameters.offer_parameters.principal_amount
        },
        &|_| true,
    )?[0]
        .clone();

    let principal_utxo_amount = lender_principal_utxo.explicit_amount();

    ft.add_input(
        PartialInput::new(lender_principal_utxo),
        Some(NativeSignature::Ecdsa),
    );

    ft.add_output(PartialOutput::new(
        lender.get_address().script_pubkey(),
        1,
        pending_offer_parameters.lender_nft_asset_id,
    ));

    if principal_utxo_amount > pending_offer_parameters.offer_parameters.principal_amount {
        ft.add_output(PartialOutput::new(
            lender.get_address().script_pubkey(),
            principal_utxo_amount - pending_offer_parameters.offer_parameters.principal_amount,
            pending_offer_parameters.principal_asset_id,
        ));
    }

    let receipt = lender.broadcast(&ft)?;

    receipt.wait()?;

    Ok(receipt.txid())
}

pub(super) fn partial_repay_offer(
    context: &simplex::elements::TestContext,
    active_offer: &mut LendingOffer,
    borrower: &Wallet,
    amount_to_repay: u64,
) -> anyhow::Result<()> {
    let provider = context.get_default_provider();

    let active_offer_parameters = *active_offer.get_parameters();

    let active_offer_utxo =
        provider.fetch_scripthash_utxos(&active_offer.get_script_pubkey())?[0].clone();
    let borrower_nft_utxo =
        borrower.get_utxos_asset(active_offer_parameters.borrower_nft_asset_id)?[0].clone();
    let (lender_vault_utxo, protocol_fee_vault_utxo) =
        get_active_offer_vaults_utxos(context, active_offer)?;

    let borrower_principal_utxo = borrower
        .get_utxos_asset(active_offer_parameters.principal_asset_id)?
        .into_iter()
        .max_by_key(|utxo| utxo.explicit_amount())
        .expect("Borrower has no principal UTXOs");

    let principal_utxo_amount = borrower_principal_utxo.explicit_amount();

    assert!(principal_utxo_amount >= amount_to_repay);

    let terms = active_offer_parameters.offer_parameters;
    let current_debt = active_offer.get_current_debt();
    let collateral_to_unlock = terms
        .get_already_unlocked_collateral(current_debt - amount_to_repay)
        - terms.get_already_unlocked_collateral(current_debt);

    let mut ft = FinalTransaction::new();

    ft.add_input(
        PartialInput::new(borrower_nft_utxo),
        Some(NativeSignature::Ecdsa),
    );
    ft.add_output(PartialOutput::new(
        borrower.get_address().script_pubkey(),
        1,
        active_offer_parameters.borrower_nft_asset_id,
    ));

    active_offer.attach_partial_repayment(
        &mut ft,
        active_offer_utxo,
        lender_vault_utxo,
        protocol_fee_vault_utxo,
        amount_to_repay,
    );

    ft.add_input(
        PartialInput::new(borrower_principal_utxo),
        Some(NativeSignature::Ecdsa),
    );

    ft.add_output(
        PartialOutput::new(
            borrower.get_address().script_pubkey(),
            collateral_to_unlock,
            active_offer_parameters.collateral_asset_id,
        )
        .with_blinding_key(borrower.get_blinding_public_key()),
    );

    if principal_utxo_amount > amount_to_repay {
        ft.add_output(PartialOutput::new(
            borrower.get_address().script_pubkey(),
            principal_utxo_amount - amount_to_repay,
            active_offer_parameters.principal_asset_id,
        ));
    }

    borrower.broadcast(&ft)?.wait()?;

    Ok(())
}

pub(super) fn full_repay_offer(
    context: &simplex::elements::TestContext,
    offer: &mut LendingOffer,
    borrower: &Wallet,
) -> anyhow::Result<()> {
    let provider = context.get_default_provider();
    let params = *offer.get_parameters();
    let debt = offer.get_current_debt();

    let offer_utxo = provider.fetch_scripthash_utxos(&offer.get_script_pubkey())?[0].clone();
    let collateral_left = offer_utxo.explicit_amount();
    let borrower_nft = borrower.get_utxos_asset(params.borrower_nft_asset_id)?[0].clone();
    let principal_utxo = borrower
        .get_utxos_asset(params.principal_asset_id)?
        .into_iter()
        .max_by_key(|utxo| utxo.explicit_amount())
        .unwrap();
    let principal_amount = principal_utxo.explicit_amount();
    let (lender_vault, fee_vault) = get_active_offer_vaults_utxos(context, offer)?;

    let mut ft = FinalTransaction::new();

    ft.add_input(
        PartialInput::new(borrower_nft),
        Some(NativeSignature::Ecdsa),
    );
    offer.attach_full_repayment(&mut ft, offer_utxo, lender_vault, fee_vault);
    ft.add_input(
        PartialInput::new(principal_utxo),
        Some(NativeSignature::Ecdsa),
    );
    // The unlocked collateral from partial repayments is confidential, and the signer may pick
    // it to pay the fee, so at least one output has to stay confidential as well.
    ft.add_output(
        PartialOutput::new(
            borrower.get_address().script_pubkey(),
            collateral_left,
            params.collateral_asset_id,
        )
        .with_blinding_key(borrower.get_blinding_public_key()),
    );

    if principal_amount > debt {
        ft.add_output(PartialOutput::new(
            borrower.get_address().script_pubkey(),
            principal_amount - debt,
            params.principal_asset_id,
        ));
    }

    borrower.broadcast(&ft)?.wait()?;

    assert_eq!(offer.get_current_debt(), 0);

    Ok(())
}

pub(super) fn get_pending_offer_utxos(
    context: &simplex::elements::TestContext,
    pending_offer: &LendingOffer,
    pending_offer_creation_txid: Txid,
) -> anyhow::Result<(Utxo, Utxo)> {
    let provider = context.get_default_provider();

    let pending_offer_utxo =
        provider.fetch_scripthash_utxos(&pending_offer.get_script_pubkey())?[0].clone();

    let pending_offer_creation_tx = provider.fetch_transaction(&pending_offer_creation_txid)?;

    let lender_nft_utxo = Utxo {
        outpoint: OutPoint::new(pending_offer_creation_txid, 3),
        txout: pending_offer_creation_tx.output[3].clone(),
        secrets: None,
    };

    Ok((pending_offer_utxo, lender_nft_utxo))
}

pub(super) fn get_active_offer_utxos(
    context: &simplex::elements::TestContext,
    active_offer: &LendingOffer,
    active_offer_creation_txid: Txid,
) -> anyhow::Result<(Utxo, Utxo)> {
    let provider = context.get_default_provider();

    let active_offer_utxo =
        provider.fetch_scripthash_utxos(&active_offer.get_script_pubkey())?[0].clone();

    let active_offer_creation_tx = provider.fetch_transaction(&active_offer_creation_txid)?;

    let lender_nft_utxo = Utxo {
        outpoint: OutPoint::new(active_offer_creation_txid, 2),
        txout: active_offer_creation_tx.output[2].clone(),
        secrets: None,
    };

    Ok((active_offer_utxo, lender_nft_utxo))
}

pub(super) fn get_lender_vault_utxo(
    context: &simplex::elements::TestContext,
    offer: &LendingOffer,
) -> anyhow::Result<Utxo> {
    let provider = context.get_default_provider();
    let lender_vault = offer.get_lender_vault();

    Ok(provider.fetch_scripthash_utxos(&lender_vault.get_script_pubkey())?[0].clone())
}

pub(super) fn get_protocol_fee_vault_utxo(
    context: &simplex::elements::TestContext,
    offer: &LendingOffer,
) -> anyhow::Result<Utxo> {
    let provider = context.get_default_provider();
    let protocol_fee_vault = offer.get_protocol_fee_vault();

    Ok(provider.fetch_scripthash_utxos(&protocol_fee_vault.get_script_pubkey())?[0].clone())
}

pub(super) fn get_active_offer_vaults_utxos(
    context: &simplex::elements::TestContext,
    offer: &LendingOffer,
) -> anyhow::Result<(Option<Utxo>, Option<Utxo>)> {
    let provider = context.get_default_provider();

    let lender_vault = offer.get_lender_vault();
    let lender_vault_utxo = if lender_vault.is_active_offer() {
        provider
            .fetch_scripthash_utxos(&lender_vault.get_script_pubkey())?
            .first()
            .cloned()
    } else {
        None
    };

    let protocol_fee_vault = offer.get_protocol_fee_vault();
    let protocol_fee_vault_utxo = if protocol_fee_vault.is_active_offer() {
        provider
            .fetch_scripthash_utxos(&protocol_fee_vault.get_script_pubkey())?
            .first()
            .cloned()
    } else {
        None
    };

    Ok((lender_vault_utxo, protocol_fee_vault_utxo))
}
