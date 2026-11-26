use lending_contracts_v2::utils::rate::RATE_SCALE;

use crate::support::case::DispatchCase;
use crate::support::expect::Rejection::Assertion;

use super::case;

#[test]
fn rejects_unknown_function() {
    case::rate_scale(RATE_SCALE)
        .unknown_function()
        .rejects(Assertion);
}

// 0. apply_rate
#[test]
fn apply_rate_matches_sdk() {
    for (amount, rate) in [
        // Nothing to take
        (0, 30_000),
        (1_000, 0),
        // The whole amount
        (1_000, RATE_SCALE),
        // Rounds down
        (1, RATE_SCALE - 1),
        (10, 15_000),
        (99_999, 1),
        // The product overflows u64, the result does not
        (u64::MAX, RATE_SCALE),
        (u64::MAX, 1),
    ] {
        let case = case::apply_rate_reference(amount, rate);

        assert!(case.sdk_accepts());

        case.accepts();
        case.off_by_one().rejects(Assertion);
    }
}

/// The result does not fit u64 at a rate above 100%.
#[test]
fn apply_rate_rejects_overflow() {
    for (amount, rate) in [(u64::MAX, RATE_SCALE + 1), (u64::MAX, u64::MAX)] {
        let case = case::apply_rate(amount, rate, u64::MAX);

        assert!(!case.sdk_accepts());

        case.rejects(Assertion);
    }
}

// 1. rate_scale
#[test]
fn rate_scale_is_one_hundred_percent() {
    case::rate_scale(RATE_SCALE).accepts();
    case::rate_scale(RATE_SCALE - 1).rejects(Assertion);
}
