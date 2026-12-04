use simplex::provider::SimplicityNetwork;
use simplex::simplicityhl::elements::AssetId;
use simplex::utils::hash_script;

use lending_contracts_v2::artifacts::tests::utils::auth::AuthProgram;
use lending_contracts_v2::artifacts::tests::utils::auth::derived_auth::{
    AuthArguments, AuthWitness,
};
use lending_contracts_v2::asset_auth::{AssetAuth, AssetAuthStorage};
use lending_contracts_v2::lending_offer::LendingOfferParameters;
use lending_contracts_v2::script_auth::{ScriptAuth, ScriptAuthStorage};

use crate::support::case::DispatchCase;
use crate::support::expect::Rejection::Assertion;

/// The functions of the test program, the script hash of an auth contract that a contract computes
/// to lock an output under it.
#[derive(Clone, Copy)]
enum Function {
    ScriptAuth = 0,
    AssetAuth = 1,
}

const FUNCTIONS: u8 = 2;

#[derive(Clone, Debug)]
struct Case {
    witness: AuthWitness,
}

impl Case {
    fn new(function: Function, tapleaf_hash: [u8; 32], expected_hash: [u8; 32]) -> Self {
        Self {
            witness: AuthWitness {
                function_index: function as u8,
                tapleaf_hash,
                auth_script_hash: [0; 32],
                auth_asset_id: [0; 32],
                expected_hash,
            },
        }
    }

    /// The same case under an index that selects no function.
    fn unknown_function(mut self) -> Self {
        self.witness.function_index = FUNCTIONS;
        self
    }

    fn with_tapleaf_hash(mut self, tapleaf_hash: [u8; 32]) -> Self {
        self.witness.tapleaf_hash = tapleaf_hash;
        self
    }

    fn expect_hash(mut self, expected_hash: [u8; 32]) -> Self {
        self.witness.expected_hash = expected_hash;
        self
    }
}

impl DispatchCase for Case {
    type Program = AuthProgram;

    fn program(&self) -> AuthProgram {
        AuthProgram::new(AuthArguments::default())
    }

    fn witness(&self) -> AuthWitness {
        self.witness.clone()
    }
}

fn network() -> SimplicityNetwork {
    SimplicityNetwork::default_regtest()
}

fn flipped(mut hash: [u8; 32]) -> [u8; 32] {
    hash[0] ^= 1;
    hash
}

/// The 32-byte values an auth contract is locked to: edges and a pattern.
fn auth_values() -> [[u8; 32]; 3] {
    [
        [0; 32],
        [0xff; 32],
        std::array::from_fn(|index| index as u8),
    ]
}

// 0. script_auth_script_hash
/// The script hash of the ScriptAuth the SDK builds for `auth_script_hash`, computed with the
/// ScriptAuth tapleaf hash the offer takes.
fn script_auth_reference(auth_script_hash: [u8; 32]) -> Case {
    let script_auth = ScriptAuth::new(ScriptAuthStorage { auth_script_hash }, network());

    let mut case = Case::new(
        Function::ScriptAuth,
        LendingOfferParameters::script_auth_tapleaf_hash(),
        hash_script(&script_auth.get_script_pubkey()),
    );
    case.witness.auth_script_hash = auth_script_hash;

    case
}

// 1. asset_auth_script_hash
/// The script hash of the AssetAuth the SDK builds for `auth_asset_id`, computed with the AssetAuth
/// tapleaf hash the offer takes.
fn asset_auth_reference(auth_asset_id: [u8; 32]) -> Case {
    let asset_auth = AssetAuth::new(
        AssetAuthStorage {
            auth_asset_id: AssetId::from_byte_array(auth_asset_id),
        },
        network(),
    );

    let mut case = Case::new(
        Function::AssetAuth,
        LendingOfferParameters::asset_auth_tapleaf_hash(),
        hash_script(&asset_auth.get_script_pubkey()),
    );
    case.witness.auth_asset_id = auth_asset_id;

    case
}

#[test]
fn rejects_unknown_function() {
    script_auth_reference([0; 32])
        .unknown_function()
        .rejects(Assertion);
}

// 0. script_auth_script_hash
#[test]
fn script_auth_script_hash_matches_sdk() {
    for auth_script_hash in auth_values() {
        let case = script_auth_reference(auth_script_hash);
        let expected_hash = case.witness.expected_hash;

        case.accepts();
        case.clone()
            .expect_hash(flipped(expected_hash))
            .rejects(Assertion);
        // The AssetAuth tapleaf gives another script
        case.with_tapleaf_hash(LendingOfferParameters::asset_auth_tapleaf_hash())
            .rejects(Assertion);
    }
}

// 1. asset_auth_script_hash
#[test]
fn asset_auth_script_hash_matches_sdk() {
    for auth_asset_id in auth_values() {
        let case = asset_auth_reference(auth_asset_id);
        let expected_hash = case.witness.expected_hash;

        case.accepts();
        case.clone()
            .expect_hash(flipped(expected_hash))
            .rejects(Assertion);
        // The ScriptAuth tapleaf gives another script
        case.with_tapleaf_hash(LendingOfferParameters::script_auth_tapleaf_hash())
            .rejects(Assertion);
    }
}
