use lending_contracts::programs::asset_auth_vault::{AssetAuthVault, AssetAuthVaultParameters};
use lending_contracts::programs::program::SimplexProgram;

use simplex::elements::{FinalTransaction, PartialInput, PartialOutput};
use simplex::simplicityhl::elements::Script;
use simplex::transaction::NativeSignature;

use super::setup::{
    check_vault_amount, issue_auth_assets, make_confidential, prepare_vault_asset,
    setup_asset_auth_vault,
};

fn default_final_vault_supplying_setup(
    context: &simplex::elements::TestContext,
    with_supplier_asset_burn: bool,
    supply_goal: u64,
) -> anyhow::Result<(AssetAuthVault, AssetAuthVaultParameters)> {
    let (supplier_asset_id, keeper_asset_id) = issue_auth_assets(context, 1, 1)?;

    let vault_asset_amount = 1_000_000;
    let vault_asset_amounts = vec![5000];

    let vault_asset_id = prepare_vault_asset(context, vault_asset_amount, vault_asset_amounts)?;

    let vault_parameters = AssetAuthVaultParameters {
        vault_asset_id,
        keeper_asset_id,
        supplier_asset_id,
        supply_goal,
        liquidation_height: 0,
        with_keeper_asset_burn: false,
        with_supplier_asset_burn,
        network: *context.get_network(),
    };

    let asset_auth_vault = setup_asset_auth_vault(context, vault_parameters, 2000)?;
    let active_vault_parameters = *asset_auth_vault.get_parameters();

    Ok((asset_auth_vault, active_vault_parameters))
}

#[simplex::test]
fn final_supply_succeeds_with_explicit_input_without_auth_burn(
    context: simplex::elements::TestContext,
) -> anyhow::Result<()> {
    let provider = context.get_default_provider();
    let signer = context.get_default_wallet();

    let supply_goal_amount = 3000;

    let (mut asset_auth_vault, vault_parameters) =
        default_final_vault_supplying_setup(&context, false, supply_goal_amount)?;

    let asset_auth_vault_utxo =
        provider.fetch_scripthash_utxos(&asset_auth_vault.get_script_pubkey())?[0].clone();

    let utxo_to_supply = signer.get_utxos_asset(vault_parameters.vault_asset_id)?[0].clone();
    let amount_to_supply = utxo_to_supply.explicit_amount();

    let amount_to_goal = supply_goal_amount - asset_auth_vault.get_already_supplied_amount();

    let supplier_auth_utxo = signer.get_utxos_asset(vault_parameters.supplier_asset_id)?[0].clone();

    let mut ft = FinalTransaction::new();

    ft.add_output(PartialOutput::new(
        signer.get_address().script_pubkey(),
        supplier_auth_utxo.explicit_amount(),
        supplier_auth_utxo.explicit_asset(),
    ));
    ft.add_input(
        PartialInput::new(supplier_auth_utxo),
        Some(NativeSignature::Ecdsa),
    );

    asset_auth_vault.attach_final_supplying(&mut ft, asset_auth_vault_utxo, 0, 0);

    ft.add_input(
        PartialInput::new(utxo_to_supply),
        Some(NativeSignature::Ecdsa),
    );

    if amount_to_supply > amount_to_goal {
        ft.add_output(
            PartialOutput::new(
                signer.get_confidential_address().script_pubkey(),
                amount_to_supply - amount_to_goal,
                vault_parameters.vault_asset_id,
            )
            .with_blinding_key(signer.get_blinding_public_key()),
        );
    }

    signer.broadcast(&ft)?.wait()?;

    check_vault_amount(&context, &asset_auth_vault, supply_goal_amount)?;

    Ok(())
}

#[simplex::test]
fn final_supply_succeeds_with_explicit_input_and_auth_burn(
    context: simplex::elements::TestContext,
) -> anyhow::Result<()> {
    let provider = context.get_default_provider();
    let signer = context.get_default_wallet();

    let supply_goal_amount = 3000;

    let (mut asset_auth_vault, vault_parameters) =
        default_final_vault_supplying_setup(&context, true, supply_goal_amount)?;

    let asset_auth_vault_utxo =
        provider.fetch_scripthash_utxos(&asset_auth_vault.get_script_pubkey())?[0].clone();

    let utxo_to_supply = signer.get_utxos_asset(vault_parameters.vault_asset_id)?[0].clone();
    let amount_to_supply = utxo_to_supply.explicit_amount();

    let amount_to_goal = supply_goal_amount - asset_auth_vault.get_already_supplied_amount();

    let supplier_auth_utxo = signer.get_utxos_asset(vault_parameters.supplier_asset_id)?[0].clone();

    let mut ft = FinalTransaction::new();

    ft.add_output(PartialOutput::new(
        Script::new_op_return(b"burn"),
        supplier_auth_utxo.explicit_amount(),
        supplier_auth_utxo.explicit_asset(),
    ));
    ft.add_input(
        PartialInput::new(supplier_auth_utxo),
        Some(NativeSignature::Ecdsa),
    );

    asset_auth_vault.attach_final_supplying(&mut ft, asset_auth_vault_utxo, 0, 0);

    ft.add_input(
        PartialInput::new(utxo_to_supply),
        Some(NativeSignature::Ecdsa),
    );

    if amount_to_supply > amount_to_goal {
        ft.add_output(
            PartialOutput::new(
                signer.get_confidential_address().script_pubkey(),
                amount_to_supply - amount_to_goal,
                vault_parameters.vault_asset_id,
            )
            .with_blinding_key(signer.get_blinding_public_key()),
        );
    }

    signer.broadcast(&ft)?.wait()?;

    check_vault_amount(&context, &asset_auth_vault, supply_goal_amount)?;

    Ok(())
}

#[simplex::test]
fn final_supply_succeeds_with_confidential_input(
    context: simplex::elements::TestContext,
) -> anyhow::Result<()> {
    let provider = context.get_default_provider();
    let signer = context.get_default_wallet();

    let supply_goal_amount = 3000;

    let (mut asset_auth_vault, vault_parameters) =
        default_final_vault_supplying_setup(&context, false, supply_goal_amount)?;

    let asset_auth_vault_utxo =
        provider.fetch_scripthash_utxos(&asset_auth_vault.get_script_pubkey())?[0].clone();

    let utxo_to_supply = signer.get_utxos_asset(vault_parameters.vault_asset_id)?[0].clone();

    let amount_to_goal = supply_goal_amount - asset_auth_vault.get_already_supplied_amount();

    make_confidential(&context, utxo_to_supply)?;

    let conf_utxo_to_supply = signer.get_utxos_asset(vault_parameters.vault_asset_id)?[0].clone();
    let amount_to_supply = conf_utxo_to_supply.unblinded_amount();

    let supplier_auth_utxo = signer.get_utxos_asset(vault_parameters.supplier_asset_id)?[0].clone();

    let mut ft = FinalTransaction::new();

    ft.add_input(
        PartialInput::new(conf_utxo_to_supply),
        Some(NativeSignature::Ecdsa),
    );
    ft.add_input(
        PartialInput::new(supplier_auth_utxo.clone()),
        Some(NativeSignature::Ecdsa),
    );

    asset_auth_vault.attach_final_supplying(&mut ft, asset_auth_vault_utxo, 1, 1);

    ft.add_output(PartialOutput::new(
        signer.get_address().script_pubkey(),
        supplier_auth_utxo.explicit_amount(),
        supplier_auth_utxo.explicit_asset(),
    ));

    if amount_to_supply > amount_to_goal {
        ft.add_output(
            PartialOutput::new(
                signer.get_confidential_address().script_pubkey(),
                amount_to_supply - amount_to_goal,
                vault_parameters.vault_asset_id,
            )
            .with_blinding_key(signer.get_blinding_public_key()),
        );
    }

    signer.broadcast(&ft)?.wait()?;

    check_vault_amount(&context, &asset_auth_vault, supply_goal_amount)?;

    Ok(())
}
