use anyhow::Context;
use lending_contracts::programs::fee_collector::{FeeCollector, FeeCollectorParameters};
use lending_contracts::programs::program::SimplexProgram;
use lending_harvester::AppContext;
use lending_harvester::commands::harvest;
use lending_harvester::config::{
    CollectorSettings, EsploraSettings, HarvestSettings, IndexerSettings, ScheduleSettings,
    Settings, WithdrawSettings,
};
use lending_harvester::state::State;
use lending_indexer::client::IndexerClient;
use simplex::elements::Utxo;
use simplex::simplicityhl::elements::{OutPoint, Script, Txid};

use super::{SeededVault, TestEnv, mempool_txids, mine, scripthash_utxos, wait_in_mempool};

impl TestEnv {
    pub fn ctx(&self) -> anyhow::Result<AppContext> {
        let settings = Settings {
            indexer: IndexerSettings {
                base_url: self.indexer_url.clone(),
            },
            esplora: EsploraSettings::new(self.esplora_url.clone(), "regtest")?,
            schedule: ScheduleSettings {
                interval_secs: 86_400,
            },
            harvest: HarvestSettings {
                min_vaults_per_tx: 1,
                max_vaults_per_tx: 25,
                mnemonic: self.harvest_mnemonic.clone(),
            },
            principal_asset: self.principal_asset.to_string(),
            collector: CollectorSettings {
                withdraw_pubkey: self.withdraw.get_schnorr_public_key().to_string(),
            },
            withdraw: WithdrawSettings {
                mnemonic: self.withdraw_mnemonic.clone(),
                destination_address: self.destination.get_address().to_string(),
            },
        };
        Ok(AppContext {
            indexer: IndexerClient::new(&settings.indexer.base_url)?,
            settings,
            state_path: self.state_path.clone(),
        })
    }

    pub fn state(&self) -> anyhow::Result<Option<State>> {
        Ok(State::load(&self.state_path)?)
    }

    pub fn write_state(&self, state: &State) -> anyhow::Result<()> {
        Ok(state.save(&self.state_path)?)
    }

    pub fn pending_txid(&self) -> anyhow::Result<Txid> {
        self.state()?
            .and_then(|state| state.pending_txid)
            .context("collector state has no pending transaction")
    }

    pub fn collector_script(&self) -> Script {
        FeeCollector::new(FeeCollectorParameters {
            withdrawal_pubkey: self.withdraw.get_schnorr_public_key(),
            network: *self.context.get_network(),
        })
        .get_script_pubkey()
    }

    pub fn collector_utxos(&self) -> anyhow::Result<Vec<Utxo>> {
        scripthash_utxos(&self.context, &self.collector_script())
    }

    /// Mines the pending transaction and settles it with a harvest pass, which also harvests any
    /// claimable vaults.
    pub async fn settle(&self, ctx: &AppContext) -> anyhow::Result<Option<State>> {
        let txid = self.pending_txid()?;
        wait_in_mempool(&self.esplora_url, txid).await?;
        mine(&self.context, 1)?;
        self.sync_indexer().await?;
        harvest(ctx).await?;
        self.state()
    }

    pub async fn harvest_round(&self, ctx: &AppContext) -> anyhow::Result<(Txid, OutPoint)> {
        harvest(ctx).await?;
        let txid = self.pending_txid()?;
        let state = self
            .settle(ctx)
            .await?
            .context("collector state is missing")?;
        anyhow::ensure!(
            state.pending_txid.is_none(),
            "settle pass broadcast another collector transaction"
        );
        let outpoint = state
            .outpoint
            .context("confirmed collector outpoint is missing")?;
        Ok((txid, outpoint))
    }

    /// Checks the collector script holds exactly one UTXO: `outpoint`, with `amount`.
    pub fn assert_collector(&self, outpoint: OutPoint, amount: u64) -> anyhow::Result<()> {
        let collector = self.collector_utxos()?;
        assert_eq!(collector.len(), 1, "collector UTXOs: {collector:?}");
        assert_eq!(collector[0].outpoint, outpoint);
        assert_eq!(collector[0].explicit_amount(), amount);
        Ok(())
    }

    /// Checks `vault` still holds its UTXO, with `amount`.
    pub fn assert_unspent(&self, vault: &SeededVault, amount: u64) -> anyhow::Result<()> {
        let utxos = scripthash_utxos(&self.context, &vault.script)?;
        assert_eq!(utxos.len(), 1, "vault UTXOs: {utxos:?}");
        assert_eq!(utxos[0].outpoint, vault.outpoint);
        assert_eq!(utxos[0].explicit_amount(), amount);
        Ok(())
    }

    /// Runs a harvest pass and checks it changes neither the collector state nor the mempool.
    pub async fn assert_harvest_is_noop(&self, ctx: &AppContext) -> anyhow::Result<()> {
        let state = self.state()?;
        let mempool = mempool_txids(&self.esplora_url)?;

        harvest(ctx).await?;

        assert_eq!(self.state()?, state);
        assert_eq!(mempool_txids(&self.esplora_url)?, mempool);
        Ok(())
    }
}
