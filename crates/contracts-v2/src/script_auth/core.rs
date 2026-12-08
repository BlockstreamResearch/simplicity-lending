use simplex::program::Program;
use simplex::provider::SimplicityNetwork;
use simplex::simplicityhl::elements::{AssetId, Script};
use simplex::transaction::{FinalTransaction, PartialOutput, UTXO};

use crate::artifacts::contracts::script_auth::ScriptAuthProgram;
use crate::artifacts::contracts::script_auth::derived_script_auth::{
    ScriptAuthArguments, ScriptAuthWitness,
};

use crate::script_auth::ScriptAuthStorage;
use crate::utils::program::{attach_program_input, with_storage};

/// Locks a UTXO until a transaction also spends an input under the stored script.
pub struct ScriptAuth {
    program: Program,
    storage: ScriptAuthStorage,
    network: SimplicityNetwork,
}

impl ScriptAuth {
    #[must_use]
    pub fn new(storage: ScriptAuthStorage, network: SimplicityNetwork) -> Self {
        Self {
            program: with_storage(Self::template(), &storage),
            storage,
            network,
        }
    }

    /// The tapleaf hash of the ScriptAuth program, which has no parameters.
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
    pub fn get_storage(&self) -> ScriptAuthStorage {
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
        let witness = ScriptAuthWitness {
            auth_input_index,
            auth_script_hash: self.storage.auth_script_hash,
        };

        attach_program_input(ft, &self.program, program_utxo, witness);
    }

    /// The program without storage, compiled once per thread: every ScriptAuth shares it.
    fn template() -> Program {
        thread_local! {
            static PROGRAM: Program = ScriptAuthProgram::new(ScriptAuthArguments::default()).as_ref().clone();
        }

        PROGRAM.with(Clone::clone)
    }
}
