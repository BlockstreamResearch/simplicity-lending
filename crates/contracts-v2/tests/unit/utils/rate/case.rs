use lending_contracts_v2::artifacts::tests::utils::rate::RateProgram;
use lending_contracts_v2::artifacts::tests::utils::rate::derived_rate::{
    RateArguments, RateWitness,
};
use lending_contracts_v2::utils::rate::{RATE_SCALE, apply_rate as sdk_apply_rate};

use crate::support::case::DispatchCase;

/// The functions of the test program.
#[derive(Clone, Copy)]
enum Function {
    ApplyRate = 0,
    RateScale = 1,
}

const FUNCTIONS: u8 = 2;

#[derive(Clone, Debug)]
pub(super) struct Case {
    witness: RateWitness,
}

impl Case {
    fn new(function: Function) -> Self {
        Self {
            witness: RateWitness {
                function_index: function as u8,
                amount: 0,
                rate: 0,
                expected: 0,
            },
        }
    }

    /// The same case under an index that selects no function.
    pub(super) fn unknown_function(mut self) -> Self {
        self.witness.function_index = FUNCTIONS;
        self
    }

    /// The same case expecting one more than it does.
    pub(super) fn off_by_one(mut self) -> Self {
        self.witness.expected = self.witness.expected.wrapping_add(1);
        self
    }

    /// Whether the SDK computes a result for the case.
    pub(super) fn sdk_accepts(&self) -> bool {
        reference(&mut self.witness.clone())
    }
}

impl DispatchCase for Case {
    type Program = RateProgram;

    fn program(&self) -> RateProgram {
        RateProgram::new(RateArguments::default())
    }

    fn witness(&self) -> RateWitness {
        self.witness.clone()
    }
}

/// Writes the SDK's result into the expected value of `witness`, and says whether the SDK computes
/// one.
pub(super) fn reference(witness: &mut RateWitness) -> bool {
    let expected = if witness.function_index == Function::ApplyRate as u8 {
        sdk_apply_rate(witness.amount, witness.rate)
    } else {
        Some(RATE_SCALE)
    };

    if let Some(expected) = expected {
        witness.expected = expected;
    }

    expected.is_some()
}

// 0. apply_rate
pub(super) fn apply_rate(amount: u64, rate: u64, expected: u64) -> Case {
    let mut case = Case::new(Function::ApplyRate);
    case.witness.amount = amount;
    case.witness.rate = rate;
    case.witness.expected = expected;

    case
}

/// The expected value comes from the SDK, and stays 0 where the SDK overflows.
pub(super) fn apply_rate_reference(amount: u64, rate: u64) -> Case {
    let mut case = apply_rate(amount, rate, 0);
    reference(&mut case.witness);

    case
}

// 1. rate_scale
pub(super) fn rate_scale(expected: u64) -> Case {
    let mut case = Case::new(Function::RateScale);
    case.witness.expected = expected;

    case
}
