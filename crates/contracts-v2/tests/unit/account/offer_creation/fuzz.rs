use simplex::fuzz::proptest::prelude::{Strategy, prop_oneof};
use simplex::{FuzzMode, TestContext};

use lending_contracts_v2::lending_offer::OfferTerms;

use crate::support::fuzz;

use super::case;

/// A duration up to the longest one, near it or anything.
fn durations() -> impl Strategy<Value = u64> {
    const MAX: u64 = OfferTerms::MAX_OFFER_DURATION;

    prop_oneof![0..=MAX, (MAX - 10)..=(MAX + 10), fuzz::amounts()]
}

// 1. assert_serviceable_terms
#[simplex::fuzz]
fn fuzz_unit_account_serviceable_terms(context: TestContext<FuzzMode>) {
    fuzz::run(
        &context,
        (fuzz::amounts(), durations(), fuzz::rates()),
        |(principal_amount, offer_duration, interest_rate)| {
            case::serviceable_terms(principal_amount, offer_duration, interest_rate)
        },
        case::reference,
    );
}
