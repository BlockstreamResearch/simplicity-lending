use lending_contracts_v2::lending_offer::{OfferTerms, SECONDS_PER_YEAR};
use lending_contracts_v2::utils::rate::RATE_SCALE;

use crate::support::case::DispatchCase;
use crate::support::expect::Rejection::{self, Assertion, PrunedBranch};

use super::case::{self, Case};

const MAX_DURATION: u64 = OfferTerms::MAX_OFFER_DURATION;
const FIVE_PERCENT: u64 = RATE_SCALE / 20;

/// The SDK accepts the case, and so does the program.
#[track_caller]
fn assert_accepts(case: Case) {
    assert!(case.sdk_accepts());

    case.accepts();
}

/// The SDK rejects the case, and the program rejects it for `reason`.
#[track_caller]
fn assert_rejects(case: Case, reason: Rejection) {
    assert!(!case.sdk_accepts());

    case.rejects(reason);
}

#[test]
fn rejects_unknown_function() {
    case::max_offer_duration_reference()
        .unknown_function()
        .rejects(Assertion);
}

// 0. max_offer_duration
#[test]
fn max_offer_duration_matches_sdk() {
    let case = case::max_offer_duration_reference();
    let expected_amount = case.expected_amount();

    case.accepts();

    for other in [expected_amount + 1, expected_amount - 1] {
        case.clone().expect_amount(other).rejects(Assertion);
    }
}

// 1. assert_serviceable_terms
#[test]
fn serviceable_terms_accepts() {
    for (principal_amount, offer_duration, interest_rate) in [
        (1_000_000, SECONDS_PER_YEAR / 12, FIVE_PERCENT),
        // The longest duration
        (1_000_000, MAX_DURATION, FIVE_PERCENT),
        // No interest: no duration, no rate or no principal. The debt over the term is at most
        // the top of u64.
        (u64::MAX, 0, FIVE_PERCENT),
        (u64::MAX, MAX_DURATION, 0),
        (0, MAX_DURATION, u64::MAX),
    ] {
        assert_accepts(case::serviceable_terms(
            principal_amount,
            offer_duration,
            interest_rate,
        ));
    }
}

#[test]
fn serviceable_terms_rejects_too_long_duration() {
    for offer_duration in [MAX_DURATION + 1, u64::MAX] {
        assert_rejects(case::serviceable_terms(1, offer_duration, 0), Assertion);
    }
}

/// The interest over the whole term does not fit in u64.
#[test]
fn serviceable_terms_rejects_interest_overflow() {
    assert_rejects(
        case::serviceable_terms(u64::MAX, SECONDS_PER_YEAR, 2 * RATE_SCALE),
        Assertion,
    );
}

/// The interest over the whole term fits in u64, the debt does not.
#[test]
fn serviceable_terms_rejects_debt_overflow() {
    for (principal_amount, offer_duration, interest_rate) in [
        (u64::MAX - 10, SECONDS_PER_YEAR, FIVE_PERCENT),
        (u64::MAX, MAX_DURATION, 1),
    ] {
        assert_rejects(
            case::serviceable_terms(principal_amount, offer_duration, interest_rate),
            PrunedBranch,
        );
    }
}
