use simplex::utils::hash_script;

use lending_contracts_v2::artifacts::tests::account::metadata::MetadataProgram;
use lending_contracts_v2::artifacts::tests::account::metadata::derived_metadata::{
    MetadataArguments, MetadataWitness,
};
use lending_contracts_v2::lending_account::{
    self, METADATA_LEN, OfferCreationParams, OfferCreationParamsTuple, OfferMetadata,
};
use lending_contracts_v2::lending_offer::OfferType;

use crate::support::case::DispatchCase;

/// The functions of the test program.
#[derive(Clone, Copy)]
enum Function {
    MetadataLen = 0,
    ContractId = 1,
    MetadataScriptHash = 2,
}

const FUNCTIONS: u8 = 3;

#[derive(Clone, Debug)]
pub(super) struct Case {
    witness: MetadataWitness,
}

impl Case {
    fn new(function: Function) -> Self {
        Self {
            witness: MetadataWitness {
                function_index: function as u8,
                tapleaf_hash: [0; 32],
                contract_id: 0,
                is_borrower_offer: false,
                params: (0, 0, 0, 0),
                expected_len: 0,
                expected_contract_id: 0,
                expected_hash: [0; 32],
            },
        }
    }

    /// The same case under an index that selects no function.
    pub(super) fn unknown_function(mut self) -> Self {
        self.witness.function_index = FUNCTIONS;
        self
    }

    pub(super) fn with_tapleaf_hash(mut self, tapleaf_hash: [u8; 32]) -> Self {
        self.witness.tapleaf_hash = tapleaf_hash;
        self
    }

    pub(super) fn with_contract_id(mut self, contract_id: u32) -> Self {
        self.witness.contract_id = contract_id;
        self
    }

    pub(super) fn with_offer_type(mut self, offer_type: OfferType) -> Self {
        self.witness.is_borrower_offer = offer_type.is_borrower_offer();
        self
    }

    pub(super) fn with_params(mut self, params: OfferCreationParamsTuple) -> Self {
        self.witness.params = params;
        self
    }

    pub(super) fn expect_len(mut self, expected_len: u8) -> Self {
        self.witness.expected_len = expected_len;
        self
    }

    pub(super) fn expect_contract_id(mut self, expected_contract_id: u32) -> Self {
        self.witness.expected_contract_id = expected_contract_id;
        self
    }

    pub(super) fn expect_hash(mut self, expected_hash: [u8; 32]) -> Self {
        self.witness.expected_hash = expected_hash;
        self
    }

    pub(super) fn expected_len(&self) -> u8 {
        self.witness.expected_len
    }

    pub(super) fn expected_contract_id(&self) -> u32 {
        self.witness.expected_contract_id
    }

    pub(super) fn expected_hash(&self) -> [u8; 32] {
        self.witness.expected_hash
    }

    pub(super) fn tapleaf_hash(&self) -> [u8; 32] {
        self.witness.tapleaf_hash
    }

    pub(super) fn contract_id(&self) -> u32 {
        self.witness.contract_id
    }

    pub(super) fn params(&self) -> OfferCreationParamsTuple {
        self.witness.params
    }
}

impl DispatchCase for Case {
    type Program = MetadataProgram;

    /// A clone of one program per thread, which shares its compilation: compiling the program takes
    /// longer than running a case.
    fn program(&self) -> MetadataProgram {
        thread_local! {
            static PROGRAM: MetadataProgram = MetadataProgram::new(MetadataArguments::default());
        }

        PROGRAM.with(Clone::clone)
    }

    fn witness(&self) -> MetadataWitness {
        self.witness.clone()
    }
}

/// Writes the SDK's result into the expected values of `witness`. The SDK computes every function,
/// so it always says so.
pub(super) fn reference(witness: &mut MetadataWitness) -> bool {
    match witness.function_index {
        index if index == Function::MetadataLen as u8 => {
            witness.expected_len = u8::try_from(METADATA_LEN).expect("the metadata length fits u8");
        }
        index if index == Function::ContractId as u8 => {
            witness.expected_contract_id =
                u32::from_be_bytes(lending_account::contract_id(witness.tapleaf_hash));
        }
        index if index == Function::MetadataScriptHash as u8 => {
            let metadata = OfferMetadata {
                contract_id: witness.contract_id.to_be_bytes(),
                offer_type: OfferType::from_is_borrower_offer(witness.is_borrower_offer),
                params: OfferCreationParams::from(witness.params),
            };

            witness.expected_hash = hash_script(&metadata.script());
        }
        _ => {}
    }

    true
}

/// `case` with its expected values from the SDK.
fn referenced(mut case: Case) -> Case {
    reference(&mut case.witness);

    case
}

// 0. metadata_len
pub(super) fn metadata_len_reference() -> Case {
    referenced(Case::new(Function::MetadataLen))
}

// 1. contract_id
pub(super) fn contract_id(tapleaf_hash: [u8; 32], expected_contract_id: u32) -> Case {
    Case::new(Function::ContractId)
        .with_tapleaf_hash(tapleaf_hash)
        .expect_contract_id(expected_contract_id)
}

pub(super) fn contract_id_reference(tapleaf_hash: [u8; 32]) -> Case {
    referenced(contract_id(tapleaf_hash, 0))
}

// 2. metadata_script_hash
pub(super) fn metadata_script_hash(
    contract_id: u32,
    offer_type: OfferType,
    params: OfferCreationParamsTuple,
    expected_hash: [u8; 32],
) -> Case {
    Case::new(Function::MetadataScriptHash)
        .with_contract_id(contract_id)
        .with_offer_type(offer_type)
        .with_params(params)
        .expect_hash(expected_hash)
}

pub(super) fn metadata_script_hash_reference(
    contract_id: u32,
    offer_type: OfferType,
    params: OfferCreationParamsTuple,
) -> Case {
    referenced(metadata_script_hash(
        contract_id,
        offer_type,
        params,
        [0; 32],
    ))
}
