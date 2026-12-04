/// The rate that stands for 100%. Every rate in the protocol uses this scale.
pub const RATE_SCALE: u64 = 100_000;

/// `amount` at `rate`, rounded down, as the contracts compute it.
///
/// `None` when the result does not fit in u64, where the contracts fail.
#[must_use]
pub fn apply_rate(amount: u64, rate: u64) -> Option<u64> {
    let result = u128::from(amount) * u128::from(rate) / u128::from(RATE_SCALE);

    u64::try_from(result).ok()
}
