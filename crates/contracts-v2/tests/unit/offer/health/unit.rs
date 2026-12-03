use lending_contracts_v2::lending_offer::CollateralPrice;
use lending_contracts_v2::utils::rate::RATE_SCALE;

use crate::support::case::DispatchCase;
use crate::support::expect::Rejection::Assertion;

use super::case::{self, Position};

fn position(
    liquidation_loan_to_value: u64,
    remaining_debt: u64,
    locked_collateral: u64,
    price: u64,
    scale: u64,
) -> Position {
    Position {
        liquidation_loan_to_value,
        remaining_debt,
        locked_collateral,
        price: CollateralPrice { price, scale },
    }
}

/// Half of the collateral value covers exactly the debt, at a price of 1.
fn at_loan_to_value() -> Position {
    position(RATE_SCALE / 2, 1_000_000, 2_000_000, 1, 1)
}

/// 80% of 50 collateral units at a price of 0.03 covers exactly the debt, with 8 decimals.
fn at_loan_to_value_with_decimals() -> Position {
    position(
        RATE_SCALE * 4 / 5,
        1_200_000,
        50_000_000,
        3_000_000,
        100_000_000,
    )
}

fn positions() -> Vec<Position> {
    let with_debt = |position: Position, remaining_debt| Position {
        remaining_debt,
        ..position
    };

    vec![
        position(RATE_SCALE * 4 / 5, 1_000_000, 2_000_000, 1, 1),
        // The debt reaches the loan to value, or stays just below it
        at_loan_to_value(),
        with_debt(at_loan_to_value(), 999_999),
        at_loan_to_value_with_decimals(),
        with_debt(at_loan_to_value_with_decimals(), 1_199_999),
        // No debt, with or without collateral
        position(RATE_SCALE / 2, 0, 1, 1, 1),
        position(RATE_SCALE / 2, 0, 0, 1, 1),
        // A worthless collateral
        position(RATE_SCALE / 2, 1, 2_000_000, 0, 1),
        // Both sides above 128 bits: equal, then each one smaller
        position(RATE_SCALE, u64::MAX, u64::MAX, u64::MAX, u64::MAX),
        position(RATE_SCALE, u64::MAX - 1, u64::MAX, u64::MAX, u64::MAX),
        position(RATE_SCALE, u64::MAX, u64::MAX, u64::MAX - 1, u64::MAX),
    ]
}

#[test]
fn rejects_unknown_function() {
    case::is_healthy_reference(at_loan_to_value())
        .unknown_function()
        .rejects(Assertion);
}

/// The offer becomes liquidatable once the debt reaches the loan to value of the collateral value.
#[test]
fn becomes_liquidatable_at_loan_to_value() {
    for (position, healthy) in [
        (at_loan_to_value(), false),
        (
            Position {
                remaining_debt: 999_999,
                ..at_loan_to_value()
            },
            true,
        ),
        (at_loan_to_value_with_decimals(), false),
    ] {
        case::is_healthy(position, healthy).accepts();
        case::is_liquidatable(position, !healthy).accepts();
    }
}

// 0. is_healthy
#[test]
fn is_healthy_matches_sdk() {
    for position in positions() {
        let case = case::is_healthy_reference(position);

        case.accepts();
        case.flipped().rejects(Assertion);
    }
}

// 1. is_liquidatable
#[test]
fn is_liquidatable_matches_sdk() {
    for position in positions() {
        let case = case::is_liquidatable_reference(position);

        case.accepts();
        case.flipped().rejects(Assertion);
    }
}
