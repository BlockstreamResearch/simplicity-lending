use std::time::Duration;

use anyhow::Context;
use lending_contracts::utils::get_random_seed;
use simplex::provider::{ProviderTrait, SimplexProvider};
use simplex::signer::Signer;
use simplex::simplicityhl::elements::{AssetId, Script, Transaction, Txid};
use simplex::transaction::partial_input::IssuanceInput;
use simplex::transaction::{FinalTransaction, NativeSignature, PartialInput, PartialOutput, UTXO};
use tokio::time::Instant;

pub fn esplora_url(context: &simplex::TestContext) -> String {
    let provider = context.get_default_provider();
    let simplex = unsafe { &*(provider as *const dyn ProviderTrait as *const SimplexProvider) };
    simplex.esplora.esplora_url.clone()
}

pub fn mine(context: &simplex::TestContext, blocks: u64) -> anyhow::Result<()> {
    let height = u64::from(context.get_default_provider().fetch_tip_height()?);
    context
        .get_network_utils()
        .mine_until_height(height + blocks)?;
    Ok(())
}

pub fn mempool_txids(esplora_url: &str) -> anyhow::Result<Vec<Txid>> {
    Ok(minreq::get(format!(
        "{}/mempool/txids",
        esplora_url.trim_end_matches('/')
    ))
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

pub fn fetch_tx(context: &simplex::TestContext, txid: &Txid) -> anyhow::Result<Transaction> {
    Ok(context.get_default_provider().fetch_transaction(txid)?)
}

pub fn utxos(signer: &Signer, asset: AssetId) -> anyhow::Result<Vec<UTXO>> {
    Ok(signer.get_utxos_asset(asset)?)
}

pub fn scripthash_utxos(
    context: &simplex::TestContext,
    script: &Script,
) -> anyhow::Result<Vec<UTXO>> {
    Ok(context
        .get_default_provider()
        .fetch_scripthash_utxos(script)?)
}

pub fn fund_scripts(
    from: &Signer,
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
    let txid = receipt.txid();
    receipt.wait()?;
    Ok(txid)
}

pub fn balance(signer: &Signer, asset: AssetId) -> anyhow::Result<u64> {
    utxos(signer, asset)?
        .into_iter()
        .try_fold(0_u64, |total, utxo| {
            total
                .checked_add(utxo.amount()?)
                .context("wallet balance overflow")
        })
}

pub fn send_lbtc(from: &Signer, to: &Signer, amount: u64) -> anyhow::Result<Txid> {
    let receipt = from.send(to.get_address().script_pubkey(), amount)?;
    let txid = receipt.txid();
    receipt.wait()?;
    Ok(txid)
}

pub fn send_asset(from: &Signer, to: &Signer, asset: AssetId, amount: u64) -> anyhow::Result<Txid> {
    let input = from
        .get_utxos_asset(asset)?
        .into_iter()
        .find(|utxo| utxo.amount().is_ok_and(|utxo_amount| utxo_amount >= amount))
        .context("wallet does not have a large enough asset UTXO")?;
    let input_amount = input.amount()?;

    let mut transaction = FinalTransaction::new();
    transaction.add_input(PartialInput::new(input), Some(NativeSignature::Ecdsa));
    transaction.add_output(PartialOutput::new(
        to.get_address().script_pubkey(),
        amount,
        asset,
    ));
    if input_amount > amount {
        transaction.add_output(PartialOutput::new(
            from.get_address().script_pubkey(),
            input_amount - amount,
            asset,
        ));
    }

    let receipt = from.broadcast(&transaction)?;
    let txid = receipt.txid();
    receipt.wait()?;
    Ok(txid)
}

pub fn issue_asset(issuer: &Signer, recipient: &Signer, amount: u64) -> anyhow::Result<AssetId> {
    const FEE_RESERVE: u64 = 500;

    let policy_asset = issuer.get_provider()?.get_network().policy_asset();
    let funding = issuer
        .get_utxos_asset(policy_asset)?
        .into_iter()
        .next()
        .context("issuer does not have a policy-asset UTXO")?;
    let policy_change = funding
        .amount()?
        .checked_sub(FEE_RESERVE)
        .context("issuer policy-asset UTXO is too small")?;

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
