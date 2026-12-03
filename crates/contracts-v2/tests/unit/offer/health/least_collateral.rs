use lending_contracts_v2::lending_offer::{CollateralPrice, is_healthy, least_healthy_collateral};
use lending_contracts_v2::utils::rate::RATE_SCALE;

const EIGHTY_PERCENT: u64 = RATE_SCALE * 4 / 5;

fn price(price: u64, scale: u64) -> CollateralPrice {
    CollateralPrice { price, scale }
}

/// The SDK's answer is healthy and one unit less is not.
#[track_caller]
fn assert_least(
    liquidation_loan_to_value: u64,
    remaining_debt: u64,
    price: CollateralPrice,
) -> u64 {
    let least = least_healthy_collateral(liquidation_loan_to_value, remaining_debt, price)
        .expect("some collateral keeps the debt healthy");

    assert!(is_healthy(
        liquidation_loan_to_value,
        remaining_debt,
        least,
        price
    ));
    assert!(!is_healthy(
        liquidation_loan_to_value,
        remaining_debt,
        least - 1,
        price
    ));

    least
}

#[test]
fn least_healthy_collateral_is_above_loan_to_value() {
    for (liquidation_loan_to_value, remaining_debt, price, least) in [
        // Half of 2_000_000 collateral units at a price of 1 covers exactly the debt
        (RATE_SCALE / 2, 1_000_000, price(1, 1), 2_000_001),
        // 80% of the value at a price of 1.5 covers the debt above 833_333.33 units
        (EIGHTY_PERCENT, 1_000_000, price(1_500, 1_000), 833_334),
        // Nothing owed still takes some collateral
        (EIGHTY_PERCENT, 0, price(1_500, 1_000), 1),
    ] {
        assert_eq!(
            assert_least(liquidation_loan_to_value, remaining_debt, price),
            least
        );
    }
}

#[test]
fn least_healthy_collateral_at_extremes() {
    for (liquidation_loan_to_value, remaining_debt, price) in [
        (1, 1, price(1, 1)),
        (u64::MAX, u64::MAX, price(u64::MAX, 1)),
        (EIGHTY_PERCENT, 1_200_000, price(3_000_000, 100_000_000)),
    ] {
        assert_least(liquidation_loan_to_value, remaining_debt, price);
    }

    assert_eq!(
        assert_least(RATE_SCALE, u64::MAX - 1, price(1, 1)),
        u64::MAX
    );
}

/// No collateral keeps the debt healthy without a loan-to-value or a price, or when it takes more
/// than u64 holds.
#[test]
fn least_healthy_collateral_is_none() {
    for (liquidation_loan_to_value, remaining_debt, price) in [
        (0, 1_000_000, price(1, 1)),
        (EIGHTY_PERCENT, 1_000_000, price(0, 1)),
        (1, u64::MAX, price(1, u64::MAX)),
        (RATE_SCALE, u64::MAX, price(1, 1)),
    ] {
        assert_eq!(
            least_healthy_collateral(liquidation_loan_to_value, remaining_debt, price),
            None
        );
        assert!(!is_healthy(
            liquidation_loan_to_value,
            remaining_debt,
            u64::MAX,
            price
        ));
    }
}
