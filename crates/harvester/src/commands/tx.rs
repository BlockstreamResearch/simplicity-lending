use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::path::Path;
use std::str::FromStr;

use lending_contracts::programs::asset_auth_vault::{AssetAuthVault, AssetAuthVaultParameters};
use lending_contracts::programs::fee_collector::FeeCollector;
use lending_contracts::programs::program::SimplexProgram;
use lending_indexer::api::ProtocolFeeVaultDto;
use simplex::elements::{
    ElementsNetwork, FinalTransaction, PartialInput, PartialOutput, Utxo, Wallet,
};
use simplex::simplicityhl::elements::{Address, AssetId, Script, Sequence, Transaction};
use simplex::transaction::NativeSignature;

use crate::AppContext;
use crate::batch::{self, BuildStep, FeeBatch};
use crate::error::HarvesterError;
use crate::state::State;

use super::core::{
    collector_utxo, harvest_signer, open_fee_collector, parse_asset_id, parse_outpoint,
    parse_vault_asset, parse_vault_u64, signer_error,
};

pub(super) fn prepare_harvest(
    ctx: &AppContext,
    path: &Path,
    state: Option<&State>,
    vaults: &[ProtocolFeeVaultDto],
    amounts: &[u64],
) -> Result<Option<FeeBatch<Transaction>>, HarvesterError> {
    let signer = harvest_signer(ctx)?;
    let collector = open_fee_collector(ctx)?;
    let collector_utxo = state
        .map(|state| collector_utxo(path, &signer, &collector, state))
        .transpose()?;
    let mut transaction = new_transaction();
    let mut keepers: HashMap<AssetId, Vec<Utxo>> = HashMap::new();
    let mut attached_keepers: HashMap<AssetId, (u32, u32)> = HashMap::new();
    let network = ctx.settings.esplora.simplicity_network();
    let principal_asset = parse_asset_id("principal_asset", &ctx.settings.principal_asset)?;
    let policy_asset = network.policy_asset();
    let change_script = signer.get_address().script_pubkey();

    let batch = batch::build(
        amounts,
        ctx.settings.harvest.min_vaults_per_tx as usize,
        ctx.settings.harvest.max_vaults_per_tx as usize,
        |index, total_amount| {
            let vault = &vaults[index];
            let program = match finalized_vault(vault, principal_asset, network) {
                Ok(program) => program,
                Err(err) => return vault_fault(&vault.offer_id, err),
            };
            let keeper_asset = program.get_parameters().keeper_asset_id;
            let wallet_has_utxo = if attached_keepers.contains_key(&keeper_asset) {
                false
            } else {
                match keeper_available(&signer, &mut keepers, keeper_asset) {
                    Ok(available) => available,
                    Err(err) => return vault_fault(&vault.offer_id, err),
                }
            };
            let keeper_choice = choose_keeper(&attached_keepers, wallet_has_utxo, keeper_asset);
            if keeper_choice == KeeperChoice::Missing {
                tracing::warn!(
                    offer_id = %vault.offer_id,
                    asset = %vault.protocol_fee_keeper_asset,
                    "skipping vault: no keeper Utxo"
                );
                return Ok(BuildStep::Skip);
            }

            let indexed_amount = amounts[index];
            let outpoint = format!("{}:{}", vault.txid, vault.vout);
            let vault_outpoint = match parse_outpoint(&vault.txid, vault.vout) {
                Ok(outpoint) => outpoint,
                Err(err) => return vault_fault(&vault.offer_id, err),
            };
            let vault_utxos = match signer.get_provider() {
                Ok(provider) => {
                    match provider.fetch_scripthash_utxos(&program.get_script_pubkey()) {
                        Ok(utxos) => utxos,
                        Err(err) => return vault_fault(&vault.offer_id, err.into()),
                    }
                }
                Err(err) => return vault_fault(&vault.offer_id, signer_error("harvest", err)),
            };
            let Some(vault_utxo) = vault_utxos
                .into_iter()
                .find(|utxo| utxo.outpoint == vault_outpoint)
            else {
                tracing::warn!(
                    offer_id = %vault.offer_id,
                    %outpoint,
                    "skipping vault: protocol-fee Utxo was not found"
                );
                return Ok(BuildStep::Skip);
            };

            let Some(on_chain) = collectable_amount(&vault_utxo, principal_asset) else {
                tracing::warn!(
                    offer_id = %vault.offer_id,
                    %outpoint,
                    "skipping vault: protocol-fee Utxo is not an explicit principal-asset output"
                );
                return Ok(BuildStep::Skip);
            };
            if on_chain != indexed_amount {
                tracing::warn!(
                    offer_id = %vault.offer_id,
                    %outpoint,
                    on_chain,
                    indexed = indexed_amount,
                    "skipping vault: on-chain amount does not match the indexer"
                );
                return Ok(BuildStep::Skip);
            }

            if let Some(collector_utxo) = &collector_utxo
                && collector_utxo
                    .explicit_amount()
                    .checked_add(total_amount)
                    .is_none()
            {
                tracing::warn!(
                    offer_id = %vault.offer_id,
                    %outpoint,
                    "skipping vault: collector amount would overflow"
                );
                return Ok(BuildStep::Skip);
            }

            let (input_keeper_index, output_keeper_index) = match keeper_choice {
                KeeperChoice::Reuse {
                    input_index,
                    output_index,
                } => (input_index, output_index),
                KeeperChoice::Attach => {
                    let keeper_utxo = match next_keeper(&signer, &mut keepers, keeper_asset) {
                        Ok(utxo) => utxo.expect("explicit keeper Utxo is cached"),
                        Err(err) => return vault_fault(&vault.offer_id, err),
                    };
                    let keeper_amount = keeper_utxo.explicit_amount();
                    let keeper_asset_id = keeper_utxo.explicit_asset();
                    let input_keeper_index = transaction.n_inputs() as u32;
                    let output_keeper_index = transaction.n_outputs() as u32;
                    transaction
                        .add_input(PartialInput::new(keeper_utxo), Some(NativeSignature::Ecdsa));
                    transaction.add_output(PartialOutput::new(
                        change_script.clone(),
                        keeper_amount,
                        keeper_asset_id,
                    ));
                    attached_keepers
                        .insert(keeper_asset, (input_keeper_index, output_keeper_index));
                    (input_keeper_index, output_keeper_index)
                }
                KeeperChoice::Missing => unreachable!("missing keeper already skipped"),
            };
            program.attach_withdrawing_all(
                &mut transaction,
                vault_utxo,
                input_keeper_index,
                output_keeper_index,
            );

            let mut prefix = transaction.clone();
            match &collector_utxo {
                Some(collector_utxo) => {
                    collector.attach_deposit(&mut prefix, collector_utxo.clone(), total_amount);
                }
                None => collector.attach_creation(&mut prefix, principal_asset, total_amount),
            }
            match signer.finalize(&prefix) {
                Ok((transaction, _)) => {
                    let tx_fee = transaction.fee_in(policy_asset);
                    Ok(BuildStep::Ready {
                        transaction,
                        tx_fee,
                    })
                }
                Err(err) => vault_fault(&vault.offer_id, signer_error("harvest", err)),
            }
        },
    )?;
    Ok(batch)
}

/// The amount of a vault Utxo the harvester can collect: explicit, in the principal asset.
fn collectable_amount(utxo: &Utxo, principal_asset: AssetId) -> Option<u64> {
    if utxo.txout.asset.explicit() == Some(principal_asset) {
        utxo.txout.value.explicit()
    } else {
        None
    }
}

fn vault_fault<T>(
    offer_id: &str,
    err: HarvesterError,
) -> Result<BuildStep<T, HarvesterError>, HarvesterError> {
    match &err {
        HarvesterError::InvalidVaultField { .. } | HarvesterError::InvalidTxid { .. } => {
            tracing::warn!(offer_id, error = %err, "skipping vault");
            Ok(BuildStep::Skip)
        }
        _ => {
            tracing::warn!(
                offer_id,
                error = %err,
                "stopping the harvest batch at this vault"
            );
            Ok(BuildStep::Stop(err))
        }
    }
}

fn finalized_vault(
    vault: &ProtocolFeeVaultDto,
    principal_asset: AssetId,
    network: ElementsNetwork,
) -> Result<AssetAuthVault, HarvesterError> {
    Ok(AssetAuthVault::new_finalized(AssetAuthVaultParameters {
        vault_asset_id: principal_asset,
        keeper_asset_id: parse_vault_asset(
            &vault.offer_id,
            "protocol_fee_keeper_asset",
            &vault.protocol_fee_keeper_asset,
        )?,
        supplier_asset_id: parse_vault_asset(
            &vault.offer_id,
            "borrower_nft_asset",
            &vault.borrower_nft_asset,
        )?,
        supply_goal: parse_vault_u64(&vault.offer_id, "supply_goal", &vault.supply_goal)?,
        liquidation_height: 0,
        with_keeper_asset_burn: false,
        with_supplier_asset_burn: false,
        network,
    }))
}

fn keeper_available(
    signer: &Wallet,
    keepers: &mut HashMap<AssetId, Vec<Utxo>>,
    asset: AssetId,
) -> Result<bool, HarvesterError> {
    cache_explicit_keepers(signer, keepers, asset)?;
    Ok(keepers.get(&asset).is_some_and(|utxos| !utxos.is_empty()))
}

fn next_keeper(
    signer: &Wallet,
    keepers: &mut HashMap<AssetId, Vec<Utxo>>,
    asset: AssetId,
) -> Result<Option<Utxo>, HarvesterError> {
    cache_explicit_keepers(signer, keepers, asset)?;
    Ok(keepers.get_mut(&asset).and_then(Vec::pop))
}

fn cache_explicit_keepers(
    signer: &Wallet,
    keepers: &mut HashMap<AssetId, Vec<Utxo>>,
    asset: AssetId,
) -> Result<(), HarvesterError> {
    if let Entry::Vacant(entry) = keepers.entry(asset) {
        entry.insert(explicit_keeper_utxos(signer.get_utxos_asset(asset)?));
    }
    Ok(())
}

fn explicit_keeper_utxos(mut utxos: Vec<Utxo>) -> Vec<Utxo> {
    utxos.retain(|utxo| utxo.txout.asset.is_explicit() && utxo.txout.value.is_explicit());
    utxos
}

fn choose_keeper(
    attached: &HashMap<AssetId, (u32, u32)>,
    wallet_has_utxo: bool,
    asset: AssetId,
) -> KeeperChoice {
    if let Some(&(input_index, output_index)) = attached.get(&asset) {
        KeeperChoice::Reuse {
            input_index,
            output_index,
        }
    } else if wallet_has_utxo {
        KeeperChoice::Attach
    } else {
        KeeperChoice::Missing
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KeeperChoice {
    Reuse { input_index: u32, output_index: u32 },
    Attach,
    Missing,
}

pub(super) fn finalize_withdrawal(
    signer: &Wallet,
    collector: &FeeCollector,
    collector_utxo: Utxo,
    destination: Script,
) -> Result<(Transaction, u64), HarvesterError> {
    let pool_amount = collector_utxo.explicit_amount();
    let asset = collector_utxo.explicit_asset();
    let mut transaction = new_transaction();
    collector.attach_withdrawal(&mut transaction, collector_utxo);
    transaction.add_output(PartialOutput::new(destination, pool_amount, asset));
    let (transaction, _fee) = signer
        .finalize(&transaction)
        .map_err(|err| signer_error("withdraw", err))?;
    Ok((transaction, pool_amount))
}

fn new_transaction() -> FinalTransaction {
    let mut transaction = FinalTransaction::new();
    transaction.set_sequence(Sequence::ENABLE_RBF_NO_LOCKTIME);
    transaction
}

pub(super) fn destination_script(
    ctx: &AppContext,
    to: Option<&str>,
) -> Result<Script, HarvesterError> {
    let address = to
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .or_else(|| {
            let configured = ctx.settings.withdraw.destination_address.trim();
            (!configured.is_empty()).then(|| configured.to_owned())
        })
        .ok_or(HarvesterError::MissingDestination)?;

    Address::from_str(&address)
        .map(|address| address.script_pubkey())
        .map_err(|_| HarvesterError::InvalidAddress { address })
}

#[cfg(test)]
mod tests {
    use std::str::FromStr;

    use simplex::elements::Utxo;
    use simplex::simplicityhl::elements::confidential::{
        self, AssetBlindingFactor, ValueBlindingFactor,
    };
    use simplex::simplicityhl::elements::secp256k1_zkp::Secp256k1;
    use simplex::simplicityhl::elements::{AssetId, OutPoint, TxOut, TxOutSecrets, Txid};

    use crate::batch::BuildStep;
    use crate::error::HarvesterError;

    #[test]
    fn a_bad_vault_field_is_skipped_and_a_signer_failure_stops_the_batch() {
        let skipped = super::vault_fault::<()>(
            "1",
            HarvesterError::InvalidVaultField {
                offer_id: "1".to_owned(),
                field: "supply_goal",
                value: "nope".to_owned(),
            },
        )
        .unwrap();
        assert!(matches!(skipped, BuildStep::Skip));

        let bad_txid = super::vault_fault::<()>(
            "1",
            HarvesterError::InvalidTxid {
                txid: "zz".to_owned(),
            },
        )
        .unwrap();
        assert!(matches!(bad_txid, BuildStep::Skip));

        let stopped = super::vault_fault::<()>(
            "1",
            HarvesterError::InsufficientFeeFunds {
                wallet: "harvest",
                required_fee: 1,
            },
        )
        .unwrap();
        assert!(matches!(
            stopped,
            BuildStep::Stop(HarvesterError::InsufficientFeeFunds { .. })
        ));
    }

    #[test]
    fn trailing_confidential_keeper_is_not_spent_before_an_explicit_one() {
        let asset = asset_id("11");
        let first = explicit_keeper(asset, 5, 1);
        let second = explicit_keeper(asset, 7, 2);
        let confidential = confidential_keeper(asset, 9, 3, false, false);
        assert_eq!(confidential.amount(), Ok(9));
        assert_eq!(confidential.asset(), Ok(asset));

        let mut keepers = super::explicit_keeper_utxos(vec![first, second, confidential]);

        let chosen = keepers.pop().expect("explicit keeper");
        assert_eq!(chosen.explicit_amount(), 7);
        assert_eq!(chosen.explicit_asset(), asset);
        assert_eq!(
            keepers
                .pop()
                .expect("earlier explicit keeper")
                .explicit_amount(),
            5
        );
        assert!(keepers.pop().is_none());
    }

    #[test]
    fn keeper_input_must_be_explicit_in_both_asset_and_amount() {
        let asset = asset_id("11");
        let explicit = explicit_keeper(asset, 5, 1);
        let blinded_amount = confidential_keeper(asset, 9, 2, true, false);
        let blinded_asset = confidential_keeper(asset, 8, 3, false, true);

        let mut keepers =
            super::explicit_keeper_utxos(vec![explicit, blinded_amount, blinded_asset]);

        assert_eq!(keepers.len(), 1);
        let chosen = keepers.pop().expect("explicit keeper");
        assert_eq!(chosen.explicit_amount(), 5);
        assert_eq!(chosen.explicit_asset(), asset);
    }

    #[test]
    fn only_a_confidential_keeper_counts_as_missing() {
        let asset = asset_id("11");
        let confidential = confidential_keeper(asset, 9, 3, false, false);
        let available = !super::explicit_keeper_utxos(vec![confidential]).is_empty();

        assert!(!available);
        assert_eq!(
            super::choose_keeper(&std::collections::HashMap::new(), available, asset),
            super::KeeperChoice::Missing
        );
    }

    #[test]
    fn one_keeper_authorizes_every_later_vault() {
        let asset = asset_id("11");
        let other = asset_id("22");
        let mut attached = std::collections::HashMap::new();

        assert_eq!(
            super::choose_keeper(&attached, true, asset),
            super::KeeperChoice::Attach
        );
        attached.insert(asset, (0, 1));
        assert_eq!(
            super::choose_keeper(&attached, false, asset),
            super::KeeperChoice::Reuse {
                input_index: 0,
                output_index: 1,
            }
        );
        assert_eq!(
            super::choose_keeper(&attached, false, other),
            super::KeeperChoice::Missing
        );
        assert_eq!(
            super::choose_keeper(&attached, true, other),
            super::KeeperChoice::Attach
        );
    }

    #[test]
    fn only_an_explicit_principal_asset_vault_can_be_collected() {
        let principal = asset_id("11");
        let other = asset_id("22");

        assert_eq!(
            super::collectable_amount(&explicit_keeper(principal, 500, 0), principal),
            Some(500)
        );
        assert_eq!(
            super::collectable_amount(&explicit_keeper(other, 500, 0), principal),
            None
        );
        for (explicit_asset, explicit_value) in [(true, false), (false, true), (false, false)] {
            let utxo = confidential_keeper(principal, 500, 0, explicit_asset, explicit_value);
            assert_eq!(super::collectable_amount(&utxo, principal), None);
        }
    }

    fn asset_id(byte: &str) -> simplex::simplicityhl::elements::AssetId {
        simplex::simplicityhl::elements::AssetId::from_str(&byte.repeat(32)).unwrap()
    }

    fn outpoint(txid: &str, vout: u32) -> OutPoint {
        OutPoint {
            txid: Txid::from_str(txid).unwrap(),
            vout,
        }
    }

    fn explicit_keeper(asset: AssetId, amount: u64, vout: u32) -> Utxo {
        Utxo {
            outpoint: outpoint(&"aa".repeat(32), vout),
            txout: TxOut::new_fee(amount, asset),
            secrets: None,
        }
    }

    fn confidential_keeper(
        asset: AssetId,
        amount: u64,
        vout: u32,
        explicit_asset: bool,
        explicit_value: bool,
    ) -> Utxo {
        let secp = Secp256k1::new();
        let asset_blinding = AssetBlindingFactor::from_slice(&[1; 32]).expect("asset blinding");
        let value_blinding = ValueBlindingFactor::from_slice(&[2; 32]).expect("value blinding");
        let blinded_asset = confidential::Asset::new_confidential(&secp, asset, asset_blinding);
        let blinded_value = confidential::Value::new_confidential_from_assetid(
            &secp,
            amount,
            asset,
            value_blinding,
            asset_blinding,
        );

        Utxo {
            outpoint: outpoint(&"bb".repeat(32), vout),
            txout: TxOut {
                asset: if explicit_asset {
                    confidential::Asset::Explicit(asset)
                } else {
                    blinded_asset
                },
                value: if explicit_value {
                    confidential::Value::Explicit(amount)
                } else {
                    blinded_value
                },
                ..TxOut::default()
            },
            secrets: Some(TxOutSecrets::new(
                asset,
                asset_blinding,
                amount,
                value_blinding,
            )),
        }
    }
}
