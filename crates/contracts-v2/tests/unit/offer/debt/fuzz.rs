use simplex::fuzz::proptest::prelude::prop_oneof;
use simplex::{FuzzMode, TestContext};

use lending_contracts_v2::lending_offer::{LendingOfferStorage, SECONDS_PER_YEAR};

use crate::offer::samples::active_storages;
use crate::support::fuzz;

use super::case;

// 1. get_accumulated_fees
#[simplex::fuzz]
fn fuzz_unit_offer_accumulated_fees(context: TestContext<FuzzMode>) {
    fuzz::run(
        &context,
        (
            fuzz::amounts(),
            fuzz::rates(),
            fuzz::amounts(),
            fuzz::amounts(),
            fuzz::amounts(),
        ),
        // The end is mostly after the start, so most cases get to the interest
        |(remaining_principal, interest_rate, start_time, elapsed, expected_amount)| {
            let end_time = start_time.wrapping_add(elapsed);

            case::accumulated_fees(remaining_principal, interest_rate, start_time, end_time)
                .expect_amount(expected_amount)
        },
        case::reference,
    );
}

// 6. debt_at
#[simplex::fuzz]
fn fuzz_unit_offer_debt_at(context: TestContext<FuzzMode>) {
    fuzz::run(
        &context,
        (
            active_storages(),
            prop_oneof![9 => 0..=10 * SECONDS_PER_YEAR, 1 => fuzz::amounts()],
            fuzz::amounts(),
            fuzz::amounts(),
        ),
        // `now` is after the interest start time, mostly within ten years, so most cases get to
        // the debt
        |(storage, elapsed, interest_due, current_debt)| {
            let now = LendingOfferStorage::from(storage)
                .interest_start_time()
                .wrapping_add(elapsed);

            case::debt_at(storage, now).expect_debt(interest_due, current_debt)
        },
        case::reference,
    );
}
