#![allow(dead_code)]
use simplex::elements::FinalTransaction;
use simplex::simplicityhl::elements::Txid;

pub fn finalize_strict_and_broadcast(
    context: &simplex::elements::TestContext,
    ft: &FinalTransaction,
) -> anyhow::Result<Txid> {
    let provider = context.get_default_provider();
    let signer = context.get_default_wallet();

    let (tx, _) = signer.finalize_strict(ft, 1.0)?;
    let receipt = provider.broadcast_transaction(&tx)?;
    Ok(receipt.txid())
}

pub fn wait_for_tx(context: &simplex::elements::TestContext, txid: &Txid) -> anyhow::Result<()> {
    Ok(context.get_default_provider().wait(txid)?)
}
