use std::time::Duration;

use anyhow::Context;
use lending_contracts::utils::get_random_seed;
use simplex::elements::{
    Elements, FinalTransaction, IssuanceInput, PartialInput, PartialOutput, SimplexProvider,
    TestContext, Utxo, Wallet,
};
use simplex::provider::ProviderTrait;
use simplex::simplicityhl::elements::{AssetId, OutPoint, Script, Transaction, Txid};
use simplex::transaction::NativeSignature;
use tokio::time::Instant;

/// The Esplora URL of the context's internal regtest.
pub fn esplora_url(context: &TestContext) -> String {
    assert!(
        context.get_config().esplora.is_none(),
        "the harvester tests run on the internal regtest"
    );
    let provider = context.get_default_provider();
    // SAFETY: with no `esplora` in its config, the context runs the internal regtest, whose
    // provider is a `SimplexProvider`. The context exposes no other way to read the URL.
    let simplex =
        unsafe { &*(provider as *const dyn ProviderTrait<Elements> as *const SimplexProvider) };
    simplex.esplora.esplora_url.clone()
}

pub fn tip_height(context: &TestContext) -> anyhow::Result<u64> {
    Ok(context.get_default_provider().fetch_tip_height()?.into())
}

pub fn mine(context: &TestContext, blocks: u64) -> anyhow::Result<()> {
    let height = tip_height(context)?;
    context
        .get_network_utils()
        .mine_until_height(height + blocks)?;
    Ok(())
}

pub fn mempool_txids(esplora_url: &str) -> anyhow::Result<Vec<Txid>> {
    Ok(minreq::get(format!("{esplora_url}/mempool/txids"))
        .send()?
        .json()?)
}

pub async fn wait_in_mempool(esplora_url: &str, txid: Txid) -> anyhow::Result<()> {
    let deadline = Instant::now() + Duration::from_secs(10);

    loop {
        if mempool_txids(esplora_url)?.contains(&txid) {
            return Ok(());
        }
        if Instant::now() >= deadline {
            anyhow::bail!("transaction {txid} did not enter the mempool");
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

pub fn fetch_tx(context: &TestContext, txid: &Txid) -> anyhow::Result<Transaction> {
    Ok(context.get_default_provider().fetch_transaction(txid)?)
}

pub fn scripthash_utxos(context: &TestContext, script: &Script) -> anyhow::Result<Vec<Utxo>> {
    Ok(context
        .get_default_provider()
        .fetch_scripthash_utxos(script)?)
}

pub fn spends(tx: &Transaction, outpoint: OutPoint) -> bool {
    tx.input
        .iter()
        .any(|input| input.previous_output == outpoint)
}

pub fn fund_scripts(
    from: &Wallet,
    asset: AssetId,
    outputs: &[(Script, u64)],
) -> anyhow::Result<Txid> {
    anyhow::ensure!(
        !outputs.is_empty(),
        "at least one funded output is required"
    );

    let total: u64 = outputs.iter().map(|(_, amount)| *amount).sum();
    let input = from
        .get_utxos_asset(asset)?
        .into_iter()
        .find(|utxo| utxo.amount().is_ok_and(|amount| amount >= total))
        .context("wallet does not have a large enough asset UTXO")?;
    let input_amount = input.amount()?;

    let mut transaction = FinalTransaction::new();
    transaction.add_input(PartialInput::new(input), Some(NativeSignature::Ecdsa));
    for (script, amount) in outputs {
        transaction.add_output(PartialOutput::new(script.clone(), *amount, asset));
    }
    if input_amount > total {
        transaction.add_output(PartialOutput::new(
            from.get_address().script_pubkey(),
            input_amount - total,
            asset,
        ));
    }

    let receipt = from.broadcast(&transaction)?;
    receipt.wait()?;
    Ok(receipt.txid())
}

pub fn balance(wallet: &Wallet, asset: AssetId) -> anyhow::Result<u64> {
    wallet
        .get_utxos_asset(asset)?
        .into_iter()
        .try_fold(0_u64, |total, utxo| {
            total
                .checked_add(utxo.amount()?)
                .context("wallet balance overflow")
        })
}

pub fn send_lbtc(from: &Wallet, to: &Wallet, amount: u64) -> anyhow::Result<Txid> {
    let receipt = from.send(to.get_address().script_pubkey(), amount)?;
    receipt.wait()?;
    Ok(receipt.txid())
}

pub fn issue_asset(issuer: &Wallet, recipient: &Wallet, amount: u64) -> anyhow::Result<AssetId> {
    const FEE_RESERVE: u64 = 500;

    let policy_asset = issuer.get_provider()?.get_network().policy_asset();
    let funding = issuer
        .get_utxos_asset(policy_asset)?
        .into_iter()
        .find(|utxo| utxo.amount().is_ok_and(|amount| amount > FEE_RESERVE))
        .context("issuer does not have a large enough policy-asset UTXO")?;
    let policy_change = funding.amount()? - FEE_RESERVE;

    let mut transaction = FinalTransaction::new();
    let issuance = transaction.add_issuance_input(
        PartialInput::new(funding),
        IssuanceInput::new_issuance(amount, 0, get_random_seed()),
        Some(NativeSignature::Ecdsa),
    );
    transaction.add_output(PartialOutput::new(
        recipient.get_address().script_pubkey(),
        amount,
        issuance.asset_id,
    ));
    transaction.add_output(PartialOutput::new(
        issuer.get_address().script_pubkey(),
        policy_change,
        policy_asset,
    ));

    issuer.broadcast(&transaction)?.wait()?;
    Ok(issuance.asset_id)
}
