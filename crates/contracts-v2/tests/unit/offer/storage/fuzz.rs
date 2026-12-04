use simplex::fuzz::proptest::prelude::any;
use simplex::{FuzzMode, TestContext};

use crate::offer::samples::storages;
use crate::support::fuzz;

use super::case;

// 0. storage_hash
#[simplex::fuzz]
fn fuzz_unit_offer_storage_hash(context: TestContext<FuzzMode>) {
    fuzz::run(
        &context,
        (storages(), any::<[u8; 32]>()),
        |(storage, expected_hash)| case::storage_hash(storage, expected_hash),
        case::reference,
    );
}

// 3. get_locked_collateral
#[simplex::fuzz]
fn fuzz_unit_offer_locked_collateral(context: TestContext<FuzzMode>) {
    fuzz::run(
        &context,
        (storages(), fuzz::amounts()),
        |(storage, expected_amount)| case::locked_collateral(storage, expected_amount),
        case::reference,
    );
}

// 4. get_remaining_principal
#[simplex::fuzz]
fn fuzz_unit_offer_remaining_principal(context: TestContext<FuzzMode>) {
    fuzz::run(
        &context,
        (storages(), fuzz::amounts()),
        |(storage, expected_amount)| case::remaining_principal(storage, expected_amount),
        case::reference,
    );
}

// 5. get_offer_end_time
#[simplex::fuzz]
fn fuzz_unit_offer_end_time(context: TestContext<FuzzMode>) {
    fuzz::run(
        &context,
        (storages(), fuzz::amounts()),
        |(storage, expected_amount)| case::offer_end_time(storage, expected_amount),
        case::reference,
    );
}

// 6. with_acceptance
#[simplex::fuzz]
fn fuzz_unit_offer_with_acceptance(context: TestContext<FuzzMode>) {
    fuzz::run(
        &context,
        (storages(), fuzz::amounts()),
        |(storage, acceptance_time)| case::with_acceptance(storage, acceptance_time),
        case::reference,
    );
}

// 7. with_repayment
#[simplex::fuzz]
fn fuzz_unit_offer_with_repayment(context: TestContext<FuzzMode>) {
    fuzz::run(
        &context,
        (
            storages(),
            fuzz::amounts(),
            fuzz::amounts(),
            fuzz::amounts(),
            fuzz::amounts(),
        ),
        |(storage, repayment_time, repaid_principal, collateral_to_unlock, unpaid_interest)| {
            case::with_repayment(
                storage,
                repayment_time,
                repaid_principal,
                collateral_to_unlock,
                unpaid_interest,
            )
        },
        case::reference,
    );
}
