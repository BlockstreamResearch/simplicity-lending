use simplex::elements::{ElementsNetwork, EsploraProvider, Wallet};

use crate::indexer::IndexerClient;

pub struct Session {
    provider: EsploraProvider,
    signer: Wallet,
    indexer: IndexerClient,
}

impl Session {
    pub fn new(provider: EsploraProvider, signer: Wallet, indexer: IndexerClient) -> Self {
        Self {
            provider,
            signer,
            indexer,
        }
    }

    pub fn provider(&self) -> &EsploraProvider {
        &self.provider
    }

    pub fn signer(&self) -> &Wallet {
        &self.signer
    }

    pub fn indexer(&self) -> &IndexerClient {
        &self.indexer
    }

    pub fn network(&self) -> ElementsNetwork {
        self.provider.network
    }

    pub fn signer_script_hex(&self) -> String {
        format!("{:x}", self.signer.get_address().script_pubkey())
    }

    pub fn into_parts(self) -> (EsploraProvider, Wallet, IndexerClient) {
        (self.provider, self.signer, self.indexer)
    }
}
