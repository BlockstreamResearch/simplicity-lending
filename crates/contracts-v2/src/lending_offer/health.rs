use crate::lending_offer::CollateralPrice;
use crate::utils::rate::RATE_SCALE;

/// The offer is healthy while the debt stays below `liquidation_loan_to_value` of the value of
/// the locked collateral:
/// `remaining_debt * RATE_SCALE * scale < liquidation_loan_to_value * locked_collateral * price`.
#[must_use]
pub fn is_healthy(
    liquidation_loan_to_value: u64,
    remaining_debt: u64,
    locked_collateral: u64,
    price: CollateralPrice,
) -> bool {
    debt_side(remaining_debt, price)
        < collateral_side(liquidation_loan_to_value, locked_collateral, price)
}

/// The offer is liquidatable once the debt reaches `liquidation_loan_to_value` of the value of
/// the locked collateral. Exactly the offers that are not healthy.
#[must_use]
pub fn is_liquidatable(
    liquidation_loan_to_value: u64,
    remaining_debt: u64,
    locked_collateral: u64,
    price: CollateralPrice,
) -> bool {
    !is_healthy(
        liquidation_loan_to_value,
        remaining_debt,
        locked_collateral,
        price,
    )
}

/// The least collateral that keeps `remaining_debt` healthy at `price`, or `None` when no amount
/// does: when `liquidation_loan_to_value` or the price is 0, or the amount exceeds u64.
///
/// The offer stays healthy with any collateral from this amount up, so the borrower can unlock
/// what is locked above it.
#[must_use]
pub fn least_healthy_collateral(
    liquidation_loan_to_value: u64,
    remaining_debt: u64,
    price: CollateralPrice,
) -> Option<u64> {
    let is_healthy_with =
        |collateral| is_healthy(liquidation_loan_to_value, remaining_debt, collateral, price);

    if !is_healthy_with(u64::MAX) {
        return None;
    }

    // More collateral keeps the offer healthy, so the healthy amounts run from the least one up to
    // u64::MAX. The least one stays in low..=high.
    let (mut low, mut high) = (0, u64::MAX);

    while low < high {
        let middle = low + (high - low) / 2;

        if is_healthy_with(middle) {
            high = middle;
        } else {
            low = middle + 1;
        }
    }

    Some(low)
}

fn debt_side(remaining_debt: u64, price: CollateralPrice) -> Wide {
    Wide::product(remaining_debt, RATE_SCALE, price.scale)
}

fn collateral_side(
    liquidation_loan_to_value: u64,
    locked_collateral: u64,
    price: CollateralPrice,
) -> Wide {
    Wide::product(liquidation_loan_to_value, locked_collateral, price.price)
}

/// An unsigned integer of up to 256 bits as `(high, low)` halves. Ordering the halves
/// lexicographically orders the numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Wide(u128, u128);

impl Wide {
    /// `a * b * c`, which always fits in 192 bits.
    fn product(a: u64, b: u64, c: u64) -> Self {
        let ab = u128::from(a) * u128::from(b);
        let c = u128::from(c);

        // ab * c = (ab_high * c) * 2^64 + ab_low * c, where each part fits in u128.
        let low_part = (ab & u128::from(u64::MAX)) * c;
        let high_part = (ab >> 64) * c;

        let (low, carry) = low_part.overflowing_add(high_part << 64);

        Self((high_part >> 64) + u128::from(carry), low)
    }
}
