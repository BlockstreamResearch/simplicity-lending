use simplex::fuzz::proptest::prelude::any;
use simplex::{FuzzMode, TestContext};

use lending_contracts_v2::lending_offer::OfferType;

use crate::support::fuzz;

use super::case;

// 1. contract_id
#[simplex::fuzz]
fn fuzz_unit_account_contract_id(context: TestContext<FuzzMode>) {
    fuzz::run(
        &context,
        (any::<[u8; 32]>(), any::<u32>()),
        |(tapleaf_hash, expected_contract_id)| {
            case::contract_id(tapleaf_hash, expected_contract_id)
        },
        case::reference,
    );
}

// 2. metadata_script_hash
#[simplex::fuzz]
fn fuzz_unit_account_metadata_script_hash(context: TestContext<FuzzMode>) {
    fuzz::run(
        &context,
        (
            any::<u32>(),
            any::<bool>(),
            (
                fuzz::amounts(),
                fuzz::amounts(),
                fuzz::amounts(),
                fuzz::amounts(),
            ),
            any::<[u8; 32]>(),
        ),
        |(contract_id, is_borrower_offer, params, expected_hash)| {
            case::metadata_script_hash(
                contract_id,
                OfferType::from_is_borrower_offer(is_borrower_offer),
                params,
                expected_hash,
            )
        },
        case::reference,
    );
}
