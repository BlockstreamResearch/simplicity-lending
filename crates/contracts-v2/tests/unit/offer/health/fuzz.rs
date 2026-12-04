use simplex::fuzz::proptest::prelude::{Strategy, any};
use simplex::{FuzzMode, TestContext};

use lending_contracts_v2::lending_offer::{CollateralPrice, price_scale};

use crate::support::fuzz;

use super::case::{self, Position};

/// Any position, with the price quoted with the decimals the contract takes.
fn positions() -> impl Strategy<Value = Position> {
    (
        fuzz::rates(),
        fuzz::amounts(),
        fuzz::amounts(),
        fuzz::amounts(),
        0..=19u32,
    )
        .prop_map(
            |(liquidation_loan_to_value, remaining_debt, locked_collateral, price, decimals)| {
                Position {
                    liquidation_loan_to_value,
                    remaining_debt,
                    locked_collateral,
                    price: CollateralPrice {
                        price,
                        scale: price_scale(decimals).expect("19 decimals fit u64"),
                    },
                }
            },
        )
}

// 0. is_healthy
#[simplex::fuzz]
fn fuzz_unit_offer_is_healthy(context: TestContext<FuzzMode>) {
    fuzz::run(
        &context,
        (positions(), any::<bool>()),
        |(position, expected)| case::is_healthy(position, expected),
        case::reference,
    );
}

// 1. is_liquidatable
#[simplex::fuzz]
fn fuzz_unit_offer_is_liquidatable(context: TestContext<FuzzMode>) {
    fuzz::run(
        &context,
        (positions(), any::<bool>()),
        |(position, expected)| case::is_liquidatable(position, expected),
        case::reference,
    );
}
