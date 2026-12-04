use simplex::provider::SimplicityNetwork;
use simplex::simplicityhl::elements::AssetId;
use simplex::utils::hash_script;

use lending_contracts_v2::artifacts::tests::utils::storage::StorageProgram;
use lending_contracts_v2::artifacts::tests::utils::storage::derived_storage::{
    StorageArguments, StorageWitness,
};
use lending_contracts_v2::lender_principal_vault::{
    LenderPrincipalVault, LenderPrincipalVaultParameters, LenderPrincipalVaultStorage,
};
use lending_contracts_v2::lending_offer::LendingOfferParameters;

use crate::support::case::DispatchCase;
use crate::support::expect::Rejection::Assertion;
use crate::vault::samples::{distinct, fresh, saturated};

/// The functions of the test program: the slot leaf of a value of each type, and the script hash of
/// a program with a single slot.
#[derive(Clone, Copy)]
enum Function {
    U256 = 0,
    Bool = 1,
    U64 = 2,
    ScriptHashWithSingleSlot = 3,
}

const FUNCTIONS: u8 = 4;

/// The program holds `slot` in its only storage slot, and the witness claims a value it holds. The
/// program accepts when the slot leaf of the claimed value gives its own script hash.
#[derive(Clone, Debug)]
struct Case {
    witness: StorageWitness,
    slot: [u8; 32],
}

impl Case {
    fn new(function: Function, slot: [u8; 32]) -> Self {
        Self {
            witness: StorageWitness {
                function_index: function as u8,
                u256_value: [0; 32],
                bool_value: false,
                u64_value: 0,
                tapleaf_hash: [0; 32],
                expected_hash: [0; 32],
            },
            slot,
        }
    }

    /// The same case under an index that selects no function.
    fn unknown_function(mut self) -> Self {
        self.witness.function_index = FUNCTIONS;
        self
    }
}

impl DispatchCase for Case {
    type Program = StorageProgram;

    fn program(&self) -> StorageProgram {
        let mut program = StorageProgram::new(StorageArguments::default()).with_storage_capacity(1);
        program.set_storage_at(0, self.slot);

        program
    }

    fn witness(&self) -> StorageWitness {
        self.witness.clone()
    }
}

// 0. get_u256_slot_leaf
fn claim_u256(slot: [u8; 32], value: [u8; 32]) -> Case {
    let mut case = Case::new(Function::U256, slot);
    case.witness.u256_value = value;

    case
}

// 1. get_bool_slot_leaf
fn claim_bool(slot: [u8; 32], value: bool) -> Case {
    let mut case = Case::new(Function::Bool, slot);
    case.witness.bool_value = value;

    case
}

// 2. get_u64_slot_leaf
fn claim_u64(slot: [u8; 32], value: u64) -> Case {
    let mut case = Case::new(Function::U64, slot);
    case.witness.u64_value = value;

    case
}

// 3. get_script_hash_with_single_slot
/// Claims that a program with `tapleaf_hash` holding `slot` has `expected_hash` as its script hash.
fn script_hash_with_single_slot(
    tapleaf_hash: [u8; 32],
    slot: [u8; 32],
    expected_hash: [u8; 32],
) -> Case {
    let mut case = Case::new(Function::ScriptHashWithSingleSlot, [0; 32]);
    case.witness.tapleaf_hash = tapleaf_hash;
    case.witness.u256_value = slot;
    case.witness.expected_hash = expected_hash;

    case
}

/// The script hash of the vault the SDK builds holding `storage`, from the vault tapleaf hash the
/// offer takes and the storage hash it computes.
fn vault_script_hash_reference(storage: &LenderPrincipalVaultStorage) -> Case {
    let parameters = LendingOfferParameters {
        vault_parameters: LenderPrincipalVaultParameters {
            principal_asset_id: AssetId::from_byte_array([0x11; 32]),
            protocol_harvester_asset_id: AssetId::from_byte_array([0x22; 32]),
            protocol_fee_rate: 1_000,
            min_vault_balance: 1,
        },
        collateral_asset_id: AssetId::from_byte_array([0x33; 32]),
        tick_utxo_asset_id: AssetId::from_byte_array([0x44; 32]),
        verifier_utxo_asset_id: AssetId::from_byte_array([0x55; 32]),
        price_feed_id: 1,
        liquidation_collateral_fee_rate: 0,
    };
    let vault = LenderPrincipalVault::new(
        parameters.vault_parameters,
        *storage,
        SimplicityNetwork::default_regtest(),
    );

    script_hash_with_single_slot(
        parameters.vault_tapleaf_hash(),
        storage.storage_hash(),
        hash_script(&vault.get_script_pubkey()),
    )
}

fn flipped(mut bytes: [u8; 32]) -> [u8; 32] {
    bytes[0] ^= 1;
    bytes
}

/// A slot holding `value` as a 32-byte big-endian number.
fn u64_slot(value: u64) -> [u8; 32] {
    let mut slot = [0; 32];
    slot[24..].copy_from_slice(&value.to_be_bytes());

    slot
}

fn bool_slot(value: bool) -> [u8; 32] {
    u64_slot(u64::from(value))
}

#[test]
fn rejects_unknown_function() {
    claim_u256([0; 32], [0; 32])
        .unknown_function()
        .rejects(Assertion);
}

// 0. get_u256_slot_leaf
#[test]
fn u256_slot_leaf_matches_storage() {
    let pattern: [u8; 32] = std::array::from_fn(|index| index as u8);

    for slot in [[0; 32], [0xff; 32], pattern] {
        claim_u256(slot, slot).accepts();

        for byte in [0, 31] {
            let mut other = slot;
            other[byte] ^= 1;

            claim_u256(slot, other).rejects(Assertion);
        }
    }
}

// 1. get_bool_slot_leaf
#[test]
fn bool_slot_leaf_matches_storage() {
    for value in [false, true] {
        claim_bool(bool_slot(value), value).accepts();
        claim_bool(bool_slot(value), !value).rejects(Assertion);
    }
}

// 2. get_u64_slot_leaf
#[test]
fn u64_slot_leaf_matches_storage() {
    for value in [0, 1, u64::MAX, 0x0102_0304_0506_0708] {
        let slot = u64_slot(value);

        claim_u64(slot, value).accepts();
        claim_u64(slot, value ^ 1).rejects(Assertion);
        claim_u64(slot, value.swap_bytes() ^ 1).rejects(Assertion);
    }
}

#[test]
fn u64_slot_leaf_takes_only_low_bytes_as_value() {
    let mut slot = u64_slot(7);
    slot[0] = 1;

    claim_u64(slot, 7).rejects(Assertion);
}

// 3. get_script_hash_with_single_slot
/// The script hash the test program has when it holds the slot.
#[test]
fn script_hash_with_single_slot_matches_holding_program() {
    let network = SimplicityNetwork::default_regtest();
    let program = StorageProgram::new(StorageArguments::default());
    let tapleaf_hash = program.get_tapleaf_hash();

    for slot in [[0; 32], [0xff; 32], u64_slot(7)] {
        let mut holding = program.clone().with_storage_capacity(1);
        holding.set_storage_at(0, slot);
        let expected_hash = holding.get_script_hash(&network);

        script_hash_with_single_slot(tapleaf_hash, slot, expected_hash).accepts();
        script_hash_with_single_slot(tapleaf_hash, flipped(slot), expected_hash).rejects(Assertion);
        script_hash_with_single_slot(flipped(tapleaf_hash), slot, expected_hash).rejects(Assertion);
    }
}

/// The script hash the offer computes for a vault is the one of the vault the SDK builds.
#[test]
fn script_hash_with_single_slot_matches_sdk_vault() {
    for storage in [fresh(), distinct(), saturated()] {
        let case = vault_script_hash_reference(&storage);

        case.accepts();

        let mut other = case.clone();
        other.witness.expected_hash = flipped(case.witness.expected_hash);
        other.rejects(Assertion);
    }
}
