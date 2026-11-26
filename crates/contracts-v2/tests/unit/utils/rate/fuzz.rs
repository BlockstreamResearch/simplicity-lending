use simplex::fuzz::proptest::prelude::any;
use simplex::{FuzzMode, TestContext};

use crate::support::fuzz;

use super::case;

// 0. apply_rate
/// Amounts and rates around the edges of the computation, with rates above 100% to reach overflow.
#[simplex::fuzz]
fn fuzz_unit_apply_rate(context: TestContext<FuzzMode>) {
    fuzz::run(
        &context,
        (fuzz::amounts(), fuzz::rates(), any::<u64>()),
        |(amount, rate, expected)| case::apply_rate(amount, rate, expected),
        case::reference,
    );
}
