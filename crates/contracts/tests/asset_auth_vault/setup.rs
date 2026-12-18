use lending_contracts::programs::asset_auth_vault::{AssetAuthVault, AssetAuthVaultParameters};

use lending_contracts::programs::program::SimplexProgram;
use lending_contracts::utils::get_random_seed;
use simplex::elements::{
    FinalTransaction, IssuanceInput, PartialInput, PartialOutput, Utxo, Wallet,
};
use simplex::simplicityhl::elements::AssetId;
use simplex::transaction::NativeSignature;

use super::common::issuance::issue_asset;
use super::common::wallet::{get_split_utxo_ft, split_first_signer_utxo};

pub(super) fn issue_auth_assets(
    context: &simplex::elements::TestContext,
    supplier_auth_asset_amount: u64,
    keeper_auth_asset_amount: u64,
) -> anyhow::Result<(AssetId, AssetId)> {
    let signer = context.get_default_wallet();

    split_first_signer_utxo(context, vec![1000, 5000, 10000]);

    let policy_utxos = signer.get_utxos_asset(context.get_network().policy_asset())?;

    let first_utxo = policy_utxos[0].clone();
    let second_utxo = policy_utxos[1].clone();

    let issuance_entropy = get_random_seed();

    let mut ft = FinalTransaction::new();

    let supplier_auth_issuance_details = ft.add_issuance_input(
        PartialInput::new(first_utxo),
        IssuanceInput::new_issuance(supplier_auth_asset_amount, 0, issuance_entropy),
        Some(NativeSignature::Ecdsa),
    );
    let keeper_auth_issuance_details = ft.add_issuance_input(
        PartialInput::new(second_utxo),
        IssuanceInput::new_issuance(keeper_auth_asset_amount, 0, issuance_entropy),
        Some(NativeSignature::Ecdsa),
    );

    ft.add_output(PartialOutput::new(
        signer.get_address().script_pubkey(),
        supplier_auth_asset_amount,
        supplier_auth_issuance_details.asset_id,
    ));
    ft.add_output(PartialOutput::new(
        signer.get_address().script_pubkey(),
        keeper_auth_asset_amount,
        keeper_auth_issuance_details.asset_id,
    ));

    signer.broadcast(&ft)?.wait()?;

    Ok((
        supplier_auth_issuance_details.asset_id,
        keeper_auth_issuance_details.asset_id,
    ))
}

pub(super) fn prepare_vault_asset(
    context: &simplex::elements::TestContext,
    total_vault_asset_amount: u64,
    split_amounts: Vec<u64>,
) -> anyhow::Result<AssetId> {
    let signer = context.get_default_wallet();

    let vault_asset_id = issue_asset(context, total_vault_asset_amount)?;

    let vault_asset_utxo = signer.get_utxos_asset(vault_asset_id)?[0].clone();

    let ft = get_split_utxo_ft(
        vault_asset_utxo,
        split_amounts,
        signer,
        *context.get_network(),
    );

    signer.broadcast(&ft)?.wait()?;

    Ok(vault_asset_id)
}

pub(super) fn make_confidential(
    context: &simplex::elements::TestContext,
    asset_utxo: Utxo,
) -> anyhow::Result<()> {
    let signer = context.get_default_wallet();

    let mut ft = FinalTransaction::new();

    ft.add_output(
        PartialOutput::new(
            signer.get_confidential_address().script_pubkey(),
            asset_utxo.explicit_amount(),
            asset_utxo.explicit_asset(),
        )
        .with_blinding_key(signer.get_blinding_public_key()),
    );
    ft.add_input(PartialInput::new(asset_utxo), Some(NativeSignature::Ecdsa));

    signer.broadcast(&ft)?.wait()?;

    Ok(())
}

pub(super) fn setup_asset_auth_vault(
    context: &simplex::elements::TestContext,
    vault_parameters: AssetAuthVaultParameters,
    already_supplied: u64,
) -> anyhow::Result<AssetAuthVault> {
    let provider = context.get_default_provider();
    let signer = context.get_default_wallet();

    let vault_asset_utxo = signer.get_utxos_asset(vault_parameters.vault_asset_id)?[0].clone();
    let vault_asset_amount = vault_asset_utxo.explicit_amount();

    assert!(vault_asset_amount >= already_supplied);

    let mut ft = FinalTransaction::new();

    ft.add_input(
        PartialInput::new(vault_asset_utxo),
        Some(NativeSignature::Ecdsa),
    );

    let asset_auth_vault = AssetAuthVault::new_active(vault_parameters, already_supplied);

    asset_auth_vault.attach_creation(&mut ft);

    if vault_asset_amount > already_supplied {
        ft.add_output(
            PartialOutput::new(
                signer.get_confidential_address().script_pubkey(),
                vault_asset_amount - already_supplied,
                vault_parameters.vault_asset_id,
            )
            .with_blinding_key(signer.get_blinding_public_key()),
        );
    }

    signer.broadcast(&ft)?.wait()?;

    let asset_auth_vault_utxo =
        provider.fetch_scripthash_utxos(&asset_auth_vault.get_script_pubkey())?[0].clone();

    assert_eq!(asset_auth_vault_utxo.explicit_amount(), already_supplied);

    Ok(asset_auth_vault)
}

pub(super) fn setup_withdrawable_on_liquidation_vault(
    context: &simplex::elements::TestContext,
    keeper: &Wallet,
    liquidation_height: u32,
    with_keeper_asset_burn: bool,
) -> anyhow::Result<(AssetAuthVault, AssetAuthVaultParameters)> {
    let (supplier_asset_id, keeper_asset_id) = issue_auth_assets(context, 1, 1)?;

    let vault_asset_id = prepare_vault_asset(context, 1_000_000, vec![5000])?;

    let supply_goal = 1000;

    let vault_parameters = AssetAuthVaultParameters {
        vault_asset_id,
        keeper_asset_id,
        supplier_asset_id,
        supply_goal,
        liquidation_height,
        with_keeper_asset_burn,
        with_supplier_asset_burn: false,
        network: *context.get_network(),
    };

    let asset_auth_vault = setup_asset_auth_vault(context, vault_parameters, supply_goal / 2)?;

    fund_keeper(context, keeper, keeper_asset_id)?;

    Ok((asset_auth_vault, vault_parameters))
}

pub(super) fn fund_keeper(
    context: &simplex::elements::TestContext,
    keeper: &Wallet,
    keeper_asset_id: AssetId,
) -> anyhow::Result<()> {
    let signer = context.get_default_wallet();

    let keeper_auth_utxo = signer.get_utxos_asset(keeper_asset_id)?[0].clone();
    let policy_utxo = signer.get_utxos_asset(context.get_network().policy_asset())?[0].clone();

    let keeper_auth_amount = keeper_auth_utxo.explicit_amount();
    let policy_amount_to_send = policy_utxo.explicit_amount() / 2;

    let mut ft = FinalTransaction::new();

    ft.add_input(
        PartialInput::new(keeper_auth_utxo),
        Some(NativeSignature::Ecdsa),
    );
    ft.add_input(PartialInput::new(policy_utxo), Some(NativeSignature::Ecdsa));

    ft.add_output(PartialOutput::new(
        keeper.get_address().script_pubkey(),
        keeper_auth_amount,
        keeper_asset_id,
    ));
    ft.add_output(PartialOutput::new(
        keeper.get_address().script_pubkey(),
        policy_amount_to_send,
        context.get_network().policy_asset(),
    ));

    signer.broadcast(&ft)?.wait()?;

    Ok(())
}

pub(super) fn final_supply(
    context: &simplex::elements::TestContext,
    asset_auth_vault: &mut AssetAuthVault,
) -> anyhow::Result<()> {
    let provider = context.get_default_provider();
    let signer = context.get_default_wallet();

    let vault_parameters = *asset_auth_vault.get_parameters();

    let amount_to_goal =
        vault_parameters.supply_goal - asset_auth_vault.get_already_supplied_amount();

    let asset_auth_vault_utxo =
        provider.fetch_scripthash_utxos(&asset_auth_vault.get_script_pubkey())?[0].clone();

    let utxo_to_supply = signer.get_utxos_asset(vault_parameters.vault_asset_id)?[0].clone();
    let vault_asset_utxo_amount = utxo_to_supply.explicit_amount();

    assert!(
        vault_asset_utxo_amount >= amount_to_goal,
        "Not enough vault assets to do the final supply"
    );

    let supplier_auth_utxo = signer.get_utxos_asset(vault_parameters.supplier_asset_id)?[0].clone();

    let mut ft = FinalTransaction::new();

    ft.add_input(
        PartialInput::new(supplier_auth_utxo.clone()),
        Some(NativeSignature::Ecdsa),
    );
    ft.add_input(
        PartialInput::new(utxo_to_supply),
        Some(NativeSignature::Ecdsa),
    );

    asset_auth_vault.attach_final_supplying(&mut ft, asset_auth_vault_utxo, 0, 1);

    ft.add_output(PartialOutput::new(
        signer.get_address().script_pubkey(),
        supplier_auth_utxo.explicit_amount(),
        supplier_auth_utxo.explicit_asset(),
    ));

    if vault_asset_utxo_amount > amount_to_goal {
        ft.add_output(PartialOutput::new(
            signer.get_address().script_pubkey(),
            vault_asset_utxo_amount - amount_to_goal,
            vault_parameters.vault_asset_id,
        ));
    }

    signer.broadcast(&ft)?.wait()?;

    Ok(())
}

pub(super) fn supply(
    context: &simplex::elements::TestContext,
    asset_auth_vault: &mut AssetAuthVault,
    amount_to_supply: u64,
) -> anyhow::Result<()> {
    let provider = context.get_default_provider();
    let signer = context.get_default_wallet();

    let vault_parameters = *asset_auth_vault.get_parameters();

    let asset_auth_vault_utxo =
        provider.fetch_scripthash_utxos(&asset_auth_vault.get_script_pubkey())?[0].clone();

    let utxo_to_supply = signer.get_utxos_asset(vault_parameters.vault_asset_id)?[0].clone();
    let vault_asset_utxo_amount = utxo_to_supply.explicit_amount();

    assert!(vault_asset_utxo_amount >= amount_to_supply);

    let supplier_auth_utxo = signer.get_utxos_asset(vault_parameters.supplier_asset_id)?[0].clone();

    let mut ft = FinalTransaction::new();

    ft.add_input(
        PartialInput::new(supplier_auth_utxo.clone()),
        Some(NativeSignature::Ecdsa),
    );
    ft.add_input(
        PartialInput::new(utxo_to_supply),
        Some(NativeSignature::Ecdsa),
    );

    asset_auth_vault.attach_supplying(&mut ft, asset_auth_vault_utxo, 0, 1, amount_to_supply);

    ft.add_output(PartialOutput::new(
        signer.get_address().script_pubkey(),
        supplier_auth_utxo.explicit_amount(),
        supplier_auth_utxo.explicit_asset(),
    ));

    if vault_asset_utxo_amount > amount_to_supply {
        ft.add_output(PartialOutput::new(
            signer.get_address().script_pubkey(),
            vault_asset_utxo_amount - amount_to_supply,
            vault_parameters.vault_asset_id,
        ));
    }

    signer.broadcast(&ft)?.wait()?;

    Ok(())
}

pub(super) fn check_vault_amount(
    context: &simplex::elements::TestContext,
    vault: &impl SimplexProgram,
    expected_amount: u64,
) -> anyhow::Result<()> {
    let provider = context.get_default_provider();

    let asset_auth_vault_utxo =
        provider.fetch_scripthash_utxos(&vault.get_script_pubkey())?[0].clone();

    assert_eq!(asset_auth_vault_utxo.explicit_amount(), expected_amount);

    Ok(())
}
