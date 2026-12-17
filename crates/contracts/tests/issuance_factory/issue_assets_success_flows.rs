use lending_contracts::programs::issuance_factory::IssuanceFactory;
use lending_contracts::programs::program::SimplexProgram;

use lending_contracts::utils::get_random_seed;
use simplex::elements::{FinalTransaction, IssuanceInput, PartialInput, PartialOutput, Utxo};
use simplex::transaction::NativeSignature;

use super::setup::setup_issuance_factory;

fn setup_default_assets_issuance(
    context: &simplex::elements::TestContext,
    ft: &mut FinalTransaction,
    issuing_utxos_count: u8,
    reissuance_flags: u64,
) -> anyhow::Result<(IssuanceFactory, Utxo)> {
    let provider = context.get_default_provider();
    let signer = context.get_default_wallet();

    let (factory_asset_id, issuance_factory, _) =
        setup_issuance_factory(context, issuing_utxos_count, reissuance_flags)?;

    let issuance_factory_utxo =
        provider.fetch_scripthash_utxos(&issuance_factory.get_script_pubkey())?[0].clone();

    let auth_nft_utxo = signer.get_utxos_asset(factory_asset_id)?[0].clone();

    ft.add_input(
        PartialInput::new(auth_nft_utxo),
        Some(NativeSignature::Ecdsa),
    );
    ft.add_output(PartialOutput::new(
        signer.get_address().script_pubkey(),
        1,
        factory_asset_id,
    ));

    Ok((issuance_factory, issuance_factory_utxo))
}

#[simplex::test]
fn issues_new_assets_without_reissuance_tokens_from_the_0_output(
    context: simplex::elements::TestContext,
) -> anyhow::Result<()> {
    let signer = context.get_default_wallet();

    let mut ft = FinalTransaction::new();

    let (issuance_factory, issuance_factory_utxo) =
        setup_default_assets_issuance(&context, &mut ft, 2, 0)?;

    let policy_utxo = signer.get_utxos_asset(context.get_network().policy_asset())?[0].clone();

    let issuance_entropy = get_random_seed();
    let first_asset_amount = 1000;
    let second_asset_amount = 2000;

    let factory_issuance_input =
        IssuanceInput::new_issuance(first_asset_amount, 0, issuance_entropy);
    let first_issuance_details = issuance_factory.attach_assets_issuance(
        &mut ft,
        issuance_factory_utxo,
        factory_issuance_input,
    );

    let second_issuance_details = ft.add_issuance_input(
        PartialInput::new(policy_utxo),
        IssuanceInput::new_issuance(second_asset_amount, 0, issuance_entropy),
        Some(NativeSignature::Ecdsa),
    );

    ft.add_output(PartialOutput::new(
        signer.get_address().script_pubkey(),
        first_asset_amount,
        first_issuance_details.asset_id,
    ));
    ft.add_output(PartialOutput::new(
        signer.get_address().script_pubkey(),
        second_asset_amount,
        second_issuance_details.asset_id,
    ));

    signer.broadcast(&ft)?.wait()?;

    Ok(())
}

#[simplex::test]
fn issues_new_assets_without_reissuance_tokens_from_the_2_output(
    context: simplex::elements::TestContext,
) -> anyhow::Result<()> {
    let alice = context.get_default_wallet();
    let bob = context.random_wallet();

    let mut ft = FinalTransaction::new();

    let policy_asset_id = context.get_network().policy_asset();
    let policy_outputs_amount = 50;

    ft.add_output(
        PartialOutput::new(
            bob.get_confidential_address().script_pubkey(),
            policy_outputs_amount,
            policy_asset_id,
        )
        .with_blinding_key(bob.get_blinding_public_key()),
    );
    ft.add_output(
        PartialOutput::new(
            bob.get_confidential_address().script_pubkey(),
            policy_outputs_amount,
            policy_asset_id,
        )
        .with_blinding_key(bob.get_blinding_public_key()),
    );

    let (issuance_factory, issuance_factory_utxo) =
        setup_default_assets_issuance(&context, &mut ft, 3, 0)?;

    let policy_utxos = alice.get_utxos_asset(policy_asset_id)?;
    let first_policy_utxo = policy_utxos[0].clone();
    let second_policy_utxo = policy_utxos[1].clone();

    let issuance_entropy = get_random_seed();
    let first_asset_amount = 1000;
    let second_asset_amount = 2000;
    let third_asset_amount = 3000;

    let factory_issuance_input =
        IssuanceInput::new_issuance(first_asset_amount, 0, issuance_entropy);
    let first_issuance_details = issuance_factory.attach_assets_issuance(
        &mut ft,
        issuance_factory_utxo,
        factory_issuance_input,
    );

    let second_issuance_details = ft.add_issuance_input(
        PartialInput::new(first_policy_utxo),
        IssuanceInput::new_issuance(second_asset_amount, 0, issuance_entropy),
        Some(NativeSignature::Ecdsa),
    );
    let third_issuance_details = ft.add_issuance_input(
        PartialInput::new(second_policy_utxo),
        IssuanceInput::new_issuance(third_asset_amount, 0, issuance_entropy),
        Some(NativeSignature::Ecdsa),
    );

    ft.add_output(PartialOutput::new(
        alice.get_address().script_pubkey(),
        first_asset_amount,
        first_issuance_details.asset_id,
    ));
    ft.add_output(PartialOutput::new(
        alice.get_address().script_pubkey(),
        second_asset_amount,
        second_issuance_details.asset_id,
    ));
    ft.add_output(PartialOutput::new(
        alice.get_address().script_pubkey(),
        third_asset_amount,
        third_issuance_details.asset_id,
    ));

    assert_eq!(ft.n_outputs(), 7);

    alice.broadcast(&ft)?.wait()?;

    Ok(())
}

#[simplex::test]
fn issues_new_assets_with_reissuance_tokens_from_the_0_output(
    context: simplex::elements::TestContext,
) -> anyhow::Result<()> {
    let signer = context.get_default_wallet();

    let mut ft = FinalTransaction::new();

    let (issuance_factory, issuance_factory_utxo) =
        setup_default_assets_issuance(&context, &mut ft, 2, 1)?;

    let policy_utxo = signer.get_utxos_asset(context.get_network().policy_asset())?[0].clone();

    let issuance_entropy = get_random_seed();
    let first_asset_amount = 1000;
    let first_inflation_amount = 5;
    let second_asset_amount = 2000;

    let factory_issuance_input =
        IssuanceInput::new_issuance(first_asset_amount, first_inflation_amount, issuance_entropy);
    let first_issuance_details = issuance_factory.attach_assets_issuance(
        &mut ft,
        issuance_factory_utxo,
        factory_issuance_input,
    );

    let second_issuance_details = ft.add_issuance_input(
        PartialInput::new(policy_utxo),
        IssuanceInput::new_issuance(second_asset_amount, 0, issuance_entropy),
        Some(NativeSignature::Ecdsa),
    );

    ft.add_output(PartialOutput::new(
        signer.get_address().script_pubkey(),
        first_asset_amount,
        first_issuance_details.asset_id,
    ));
    ft.add_output(PartialOutput::new(
        signer.get_address().script_pubkey(),
        second_asset_amount,
        second_issuance_details.asset_id,
    ));
    ft.add_output(
        PartialOutput::new(
            signer.get_address().script_pubkey(),
            first_inflation_amount,
            first_issuance_details.inflation_asset_id,
        )
        .with_blinding_key(signer.get_blinding_public_key()),
    );

    signer.broadcast(&ft)?.wait()?;

    Ok(())
}

#[simplex::test]
fn issues_new_assets_with_reissuance_tokens_from_the_2_output(
    context: simplex::elements::TestContext,
) -> anyhow::Result<()> {
    let alice = context.get_default_wallet();
    let bob = context.random_wallet();

    let mut ft = FinalTransaction::new();

    let policy_asset_id = context.get_network().policy_asset();
    let policy_outputs_amount = 50;

    ft.add_output(
        PartialOutput::new(
            bob.get_confidential_address().script_pubkey(),
            policy_outputs_amount,
            policy_asset_id,
        )
        .with_blinding_key(bob.get_blinding_public_key()),
    );
    ft.add_output(
        PartialOutput::new(
            bob.get_confidential_address().script_pubkey(),
            policy_outputs_amount,
            policy_asset_id,
        )
        .with_blinding_key(bob.get_blinding_public_key()),
    );

    let (issuance_factory, issuance_factory_utxo) =
        setup_default_assets_issuance(&context, &mut ft, 3, 5)?;

    let policy_utxos = alice.get_utxos_asset(policy_asset_id)?;
    let first_policy_utxo = policy_utxos[0].clone();
    let second_policy_utxo = policy_utxos[1].clone();

    let issuance_entropy = get_random_seed();
    let first_asset_amount = 1000;
    let first_inflation_amount = 5;
    let second_asset_amount = 2000;
    let third_asset_amount = 3000;
    let third_inflation_amount = 15;

    let factory_issuance_input =
        IssuanceInput::new_issuance(first_asset_amount, first_inflation_amount, issuance_entropy);
    let first_issuance_details = issuance_factory.attach_assets_issuance(
        &mut ft,
        issuance_factory_utxo,
        factory_issuance_input,
    );

    let second_issuance_details = ft.add_issuance_input(
        PartialInput::new(first_policy_utxo),
        IssuanceInput::new_issuance(second_asset_amount, 0, issuance_entropy),
        Some(NativeSignature::Ecdsa),
    );
    let third_issuance_details = ft.add_issuance_input(
        PartialInput::new(second_policy_utxo),
        IssuanceInput::new_issuance(third_asset_amount, third_inflation_amount, issuance_entropy),
        Some(NativeSignature::Ecdsa),
    );

    ft.add_output(PartialOutput::new(
        alice.get_address().script_pubkey(),
        first_asset_amount,
        first_issuance_details.asset_id,
    ));
    ft.add_output(PartialOutput::new(
        alice.get_address().script_pubkey(),
        second_asset_amount,
        second_issuance_details.asset_id,
    ));
    ft.add_output(PartialOutput::new(
        alice.get_address().script_pubkey(),
        third_asset_amount,
        third_issuance_details.asset_id,
    ));
    ft.add_output(
        PartialOutput::new(
            alice.get_address().script_pubkey(),
            first_inflation_amount,
            first_issuance_details.inflation_asset_id,
        )
        .with_blinding_key(alice.get_blinding_public_key()),
    );
    ft.add_output(
        PartialOutput::new(
            alice.get_address().script_pubkey(),
            third_inflation_amount,
            third_issuance_details.inflation_asset_id,
        )
        .with_blinding_key(alice.get_blinding_public_key()),
    );

    assert_eq!(ft.n_outputs(), 9);

    alice.broadcast(&ft)?.wait()?;

    Ok(())
}
