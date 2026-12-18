use lending_contracts::programs::asset_auth_vault::{AssetAuthVault, AssetAuthVaultParameters};
use lending_contracts::programs::program::SimplexProgram;

use simplex::elements::{FinalTransaction, PartialInput, PartialOutput};
use simplex::simplicityhl::elements::Script;
use simplex::transaction::NativeSignature;

use super::setup::{final_supply, issue_auth_assets, prepare_vault_asset, setup_asset_auth_vault};

fn default_vault_supplying_setup(
    context: &simplex::elements::TestContext,
    supply_goal: u64,
) -> anyhow::Result<(AssetAuthVault, AssetAuthVaultParameters)> {
    let (supplier_asset_id, keeper_asset_id) = issue_auth_assets(context, 1, 1)?;

    let vault_asset_amount = 1_000_000;
    let vault_asset_amounts = vec![5000, 5000, 5000];

    let vault_asset_id = prepare_vault_asset(context, vault_asset_amount, vault_asset_amounts)?;

    let vault_parameters = AssetAuthVaultParameters {
        vault_asset_id,
        keeper_asset_id,
        supplier_asset_id,
        supply_goal,
        liquidation_height: 0,
        with_keeper_asset_burn: false,
        with_supplier_asset_burn: false,
        network: *context.get_network(),
    };

    let asset_auth_vault = setup_asset_auth_vault(context, vault_parameters, 3000)?;
    let active_vault_parameters = *asset_auth_vault.get_parameters();

    Ok((asset_auth_vault, active_vault_parameters))
}

#[simplex::test]
fn fails_to_supply_to_finalized_vault(
    context: simplex::elements::TestContext,
) -> anyhow::Result<()> {
    let provider = context.get_default_provider();
    let signer = context.get_default_wallet();

    let (mut asset_auth_vault, vault_parameters) = default_vault_supplying_setup(&context, 7_000)?;

    final_supply(&context, &mut asset_auth_vault)?;

    let asset_auth_vault_utxo =
        provider.fetch_scripthash_utxos(&asset_auth_vault.get_script_pubkey())?[0].clone();

    let utxo_to_supply = signer.get_utxos_asset(vault_parameters.vault_asset_id)?[0].clone();
    let amount_to_supply = utxo_to_supply.explicit_amount();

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

    asset_auth_vault.attach_supplying(&mut ft, asset_auth_vault_utxo, 0, 0, amount_to_supply);

    ft.add_input(
        PartialInput::new(utxo_to_supply),
        Some(NativeSignature::Ecdsa),
    );

    let result = signer.finalize(&ft);

    assert!(
        result.is_err(),
        "expected finalize to fail, but it succeeded"
    );

    Ok(())
}

#[simplex::test]
fn fails_to_supply_when_auth_utxo_is_invalid(
    context: simplex::elements::TestContext,
) -> anyhow::Result<()> {
    let provider = context.get_default_provider();
    let signer = context.get_default_wallet();

    let (asset_auth_vault, vault_parameters) = default_vault_supplying_setup(&context, 1_000_000)?;
    let already_supplied = asset_auth_vault.get_already_supplied_amount();

    let asset_auth_vault_utxo =
        provider.fetch_scripthash_utxos(&asset_auth_vault.get_script_pubkey())?[0].clone();

    let invalid_auth_index_pairs = [(0, 1), (1, 0), (1, 1)];

    for auth_index_pair in invalid_auth_index_pairs {
        let utxo_to_supply = signer.get_utxos_asset(vault_parameters.vault_asset_id)?[0].clone();
        let amount_to_supply = utxo_to_supply.explicit_amount();

        let supplier_auth_utxo =
            signer.get_utxos_asset(vault_parameters.supplier_asset_id)?[0].clone();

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
        ft.add_input(
            PartialInput::new(utxo_to_supply),
            Some(NativeSignature::Ecdsa),
        );

        let mut vault = AssetAuthVault::new_active(vault_parameters, already_supplied);
        vault.attach_supplying(
            &mut ft,
            asset_auth_vault_utxo.clone(),
            auth_index_pair.0,
            auth_index_pair.1,
            amount_to_supply,
        );

        let result = signer.finalize(&ft);

        assert!(
            result.is_err(),
            "expected finalize to fail, but it succeeded"
        );
    }

    Ok(())
}

#[simplex::test]
fn fails_to_supply_when_auth_utxo_burned_but_burn_flag_was_not_set(
    context: simplex::elements::TestContext,
) -> anyhow::Result<()> {
    let provider = context.get_default_provider();
    let signer = context.get_default_wallet();

    let (mut asset_auth_vault, vault_parameters) = default_vault_supplying_setup(&context, 5_000)?;

    let asset_auth_vault_utxo =
        provider.fetch_scripthash_utxos(&asset_auth_vault.get_script_pubkey())?[0].clone();

    let utxo_to_supply = signer.get_utxos_asset(vault_parameters.vault_asset_id)?[0].clone();
    let amount_to_supply = utxo_to_supply.explicit_amount();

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

    asset_auth_vault.attach_supplying(&mut ft, asset_auth_vault_utxo, 0, 0, amount_to_supply);

    ft.add_input(
        PartialInput::new(utxo_to_supply),
        Some(NativeSignature::Ecdsa),
    );

    let result = signer.finalize(&ft);

    assert!(
        result.is_err(),
        "expected finalize to fail, but it succeeded"
    );

    Ok(())
}
