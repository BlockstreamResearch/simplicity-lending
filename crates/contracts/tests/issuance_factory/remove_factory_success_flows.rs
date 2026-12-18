use lending_contracts::programs::program::SimplexProgram;

use simplex::elements::{FinalTransaction, PartialInput};

use simplex::transaction::NativeSignature;

use super::setup::setup_issuance_factory;

#[simplex::test]
fn removes_issuance_factory_correctly(
    context: simplex::elements::TestContext,
) -> anyhow::Result<()> {
    let provider = context.get_default_provider();
    let signer = context.get_default_wallet();

    let (factory_asset_id, issuance_factory, _) = setup_issuance_factory(&context, 2, 0)?;

    let mut ft = FinalTransaction::new();

    let issuance_factory_utxo =
        provider.fetch_scripthash_utxos(&issuance_factory.get_script_pubkey())?[0].clone();

    let auth_nft_utxo = signer.get_utxos_asset(factory_asset_id)?[0].clone();

    issuance_factory.attach_factory_removing(&mut ft, issuance_factory_utxo);

    ft.add_input(
        PartialInput::new(auth_nft_utxo),
        Some(NativeSignature::Ecdsa),
    );

    signer.broadcast(&ft)?.wait()?;

    Ok(())
}
