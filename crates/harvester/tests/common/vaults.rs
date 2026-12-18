use anyhow::Context;
use lending_contracts::programs::asset_auth_vault::AssetAuthVault;
use lending_contracts::programs::issuance_factory::{IssuanceFactory, IssuanceFactoryParameters};
use lending_contracts::programs::lending::{LendingOfferParameters, OfferParameters};
use lending_contracts::programs::program::SimplexProgram;
use lending_contracts::utils::get_random_seed;
use lending_indexer::indexer::{
    insert_factory, insert_offer, insert_offer_vault, update_offer_status,
};
use lending_indexer::models::{FactoryModel, OfferModel, OfferStatus, OfferVaultModel, VaultType};
use simplex::elements::ElementsNetwork;
use simplex::simplicityhl::elements::{AssetId, OutPoint, Script, Txid};

use super::{PROTOCOL_FEE_RATE, TestEnv, fetch_tx, fund_scripts};

#[derive(Clone, Copy)]
pub struct VaultSpec {
    amount: u64,
    keeper: AssetId,
    indexed_amount: Option<u64>,
    on_chain: bool,
}

impl VaultSpec {
    pub fn new(amount: u64, keeper: AssetId) -> Self {
        Self {
            amount,
            keeper,
            indexed_amount: None,
            on_chain: true,
        }
    }

    pub fn indexed_as(mut self, amount: u64) -> Self {
        self.indexed_amount = Some(amount);
        self
    }

    pub fn indexer_only(mut self) -> Self {
        self.on_chain = false;
        self
    }
}

pub struct SeededVault {
    pub offer_id: i64,
    pub outpoint: OutPoint,
    pub script: Script,
}

struct PreparedVault {
    spec: VaultSpec,
    params: LendingOfferParameters,
    script: Script,
}

impl TestEnv {
    /// Seeds finalized protocol-fee vaults of `amounts`, all guarded by the harvester's keeper.
    pub async fn seed_keeper_vaults(&self, amounts: &[u64]) -> anyhow::Result<Vec<SeededVault>> {
        let specs: Vec<_> = amounts
            .iter()
            .map(|&amount| VaultSpec::new(amount, self.keeper_asset))
            .collect();

        self.seed_vaults(&specs).await
    }

    /// Funds the on-chain vaults in one transaction and indexes every vault as a finalized
    /// protocol-fee vault of a repaid offer.
    pub async fn seed_vaults(&self, specs: &[VaultSpec]) -> anyhow::Result<Vec<SeededVault>> {
        if specs.is_empty() {
            return Ok(Vec::new());
        }

        // Index earlier blocks first: the height bump at the end skips only the funding block.
        self.sync_indexer().await?;
        let network = *self.context.get_network();
        let tip = self.context.get_default_provider().fetch_tip_height()?;
        let prepared = specs
            .iter()
            .map(|&spec| {
                let params =
                    offer_params(self.principal_asset, spec.keeper, spec.amount, tip, network)?;
                let script =
                    AssetAuthVault::new_finalized(params.get_protocol_fee_vault_parameters())
                        .get_script_pubkey();
                Ok(PreparedVault {
                    spec,
                    params,
                    script,
                })
            })
            .collect::<anyhow::Result<Vec<_>>>()?;

        let funded: Vec<_> = prepared
            .iter()
            .filter(|vault| vault.spec.on_chain)
            .map(|vault| (vault.script.clone(), vault.spec.amount))
            .collect();
        let funding_tx = if funded.is_empty() {
            None
        } else {
            let txid = fund_scripts(self.funder(), self.principal_asset, &funded)?;
            Some(fetch_tx(&self.context, &txid)?)
        };
        let height = self.context.get_default_provider().fetch_tip_height()?;

        let mut sql_tx = self.pool.begin().await?;
        let factory_id = match self.factory_id.get() {
            Some(&id) => id,
            None => {
                let factory = dummy_factory(network);
                insert_factory(&mut sql_tx, &factory)
                    .await?
                    .context("factory insert returned no id")?;
                factory.id
            }
        };

        let mut seeded = Vec::with_capacity(prepared.len());
        for vault in prepared {
            let outpoint = if vault.spec.on_chain {
                let tx = funding_tx
                    .as_ref()
                    .expect("on-chain vaults share the funding transaction");
                let vout = tx
                    .output
                    .iter()
                    .position(|output| output.script_pubkey == vault.script)
                    .context("funded vault output is missing")?;
                OutPoint {
                    txid: tx.txid(),
                    vout: u32::try_from(vout)?,
                }
            } else {
                OutPoint {
                    txid: random_txid(),
                    vout: 0,
                }
            };

            let mut offer =
                OfferModel::new(&vault.params, factory_id, u64::from(height), random_txid());
            offer.current_debt = 0;
            let offer_id = insert_offer(&mut sql_tx, &offer)
                .await?
                .context("offer insert returned no id")?;
            update_offer_status(
                &mut sql_tx,
                offer_id,
                OfferStatus::Repaid,
                u64::from(height),
            )
            .await?;

            let supply_goal = vault.params.offer_parameters.get_total_protocol_fee() as i64;
            insert_offer_vault(
                &mut sql_tx,
                &OfferVaultModel {
                    id: 0,
                    offer_id,
                    vault_type: VaultType::ProtocolFee,
                    txid: outpoint.txid.as_byte_array().to_vec(),
                    vout: outpoint.vout as i32,
                    amount: vault.spec.indexed_amount.unwrap_or(vault.spec.amount) as i64,
                    already_supplied: supply_goal,
                    is_finalized: true,
                    created_at_height: i64::from(height),
                    updated_at_height: i64::from(height),
                    spent_txid: None,
                    spent_at_height: None,
                },
            )
            .await?;

            seeded.push(SeededVault {
                offer_id,
                outpoint,
                script: vault.script,
            });
        }
        sql_tx.commit().await?;

        let _ = self.factory_id.set(factory_id);
        self.indexed_height.set(u64::from(height));

        Ok(seeded)
    }
}

fn offer_params(
    principal: AssetId,
    keeper: AssetId,
    protocol_fee: u64,
    tip: u32,
    network: ElementsNetwork,
) -> anyhow::Result<LendingOfferParameters> {
    let principal_amount = protocol_fee
        .checked_mul(100)
        .context("protocol-fee amount is too large")?;
    let params = LendingOfferParameters {
        collateral_asset_id: random_asset(),
        principal_asset_id: principal,
        borrower_nft_asset_id: random_asset(),
        lender_nft_asset_id: random_asset(),
        protocol_fee_keeper_asset_id: keeper,
        offer_parameters: OfferParameters {
            collateral_amount: 3_000,
            principal_amount,
            loan_expiration_time: tip.saturating_add(1_000),
            principal_interest_rate: 1_000,
            protocol_fee_rate: PROTOCOL_FEE_RATE,
        },
        network,
    };
    anyhow::ensure!(
        params.offer_parameters.get_total_protocol_fee() == protocol_fee,
        "protocol fee for principal {principal_amount} is {}, not {protocol_fee}",
        params.offer_parameters.get_total_protocol_fee()
    );
    Ok(params)
}

fn dummy_factory(network: ElementsNetwork) -> FactoryModel {
    FactoryModel::new(
        &IssuanceFactory::new(IssuanceFactoryParameters {
            issuing_utxos_count: 2,
            reissuance_flags: 0,
            network,
        }),
        random_asset(),
        1,
        random_txid(),
    )
}

fn random_asset() -> AssetId {
    AssetId::from_byte_array(get_random_seed())
}

fn random_txid() -> Txid {
    Txid::from_byte_array(get_random_seed())
}
