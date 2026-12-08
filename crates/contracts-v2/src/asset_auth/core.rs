use simplex::program::Program;
use simplex::provider::SimplicityNetwork;
use simplex::simplicityhl::elements::{AssetId, Script};
use simplex::transaction::{FinalTransaction, PartialOutput, UTXO};

use crate::artifacts::contracts::asset_auth::AssetAuthProgram;
use crate::artifacts::contracts::asset_auth::derived_asset_auth::{
    AssetAuthArguments, AssetAuthWitness,
};

use crate::asset_auth::AssetAuthStorage;
use crate::utils::program::{attach_program_input, with_storage};

/// Locks a UTXO until a transaction also spends an input that holds the stored asset.
pub struct AssetAuth {
    program: Program,
    storage: AssetAuthStorage,
    network: SimplicityNetwork,
}

impl AssetAuth {
    #[must_use]
    pub fn new(storage: AssetAuthStorage, network: SimplicityNetwork) -> Self {
        Self {
            program: with_storage(Self::template(), &storage),
            storage,
            network,
        }
    }

    /// The tapleaf hash of the AssetAuth program, which has no parameters.
    #[must_use]
    pub fn tapleaf_hash() -> [u8; 32] {
        Self::template().get_tapleaf_hash()
    }

    #[must_use]
    pub fn get_script_pubkey(&self) -> Script {
        self.program.get_script_pubkey(&self.network)
    }

    #[must_use]
    pub fn get_script_hash(&self) -> [u8; 32] {
        self.program.get_script_hash(&self.network)
    }

    #[must_use]
    pub fn get_network(&self) -> &SimplicityNetwork {
        &self.network
    }

    #[must_use]
    pub fn get_storage(&self) -> AssetAuthStorage {
        self.storage
    }

    pub fn attach_creation(&self, ft: &mut FinalTransaction, amount: u64, asset_id: AssetId) {
        ft.add_output(PartialOutput::new(
            self.get_script_pubkey(),
            amount,
            asset_id,
        ));
    }

    pub fn attach_unlocking(
        &self,
        ft: &mut FinalTransaction,
        program_utxo: UTXO,
        auth_input_index: u32,
    ) {
        let witness = AssetAuthWitness {
            auth_input_index,
            auth_asset_id: self.storage.auth_asset_id.to_byte_array(),
        };

        attach_program_input(ft, &self.program, program_utxo, witness);
    }

    /// The program without storage, compiled once per thread: every AssetAuth shares it.
    fn template() -> Program {
        thread_local! {
            static PROGRAM: Program = AssetAuthProgram::new(AssetAuthArguments::default()).as_ref().clone();
        }

        PROGRAM.with(Clone::clone)
    }
}
