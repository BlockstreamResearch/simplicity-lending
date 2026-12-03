use lending_contracts_v2::artifacts::tests::offer::health::HealthProgram;
use lending_contracts_v2::artifacts::tests::offer::health::derived_health::{
    HealthArguments, HealthWitness,
};
use lending_contracts_v2::lending_offer::{self, CollateralPrice};

use crate::support::case::DispatchCase;

/// The functions of the test program.
#[derive(Clone, Copy)]
enum Function {
    IsHealthy = 0,
    IsLiquidatable = 1,
}

const FUNCTIONS: u8 = 2;

/// The values both functions take.
#[derive(Clone, Copy, Debug)]
pub(super) struct Position {
    pub liquidation_loan_to_value: u64,
    pub remaining_debt: u64,
    pub locked_collateral: u64,
    pub price: CollateralPrice,
}

#[derive(Clone, Debug)]
pub(super) struct Case {
    witness: HealthWitness,
}

impl Case {
    fn new(function: Function, position: Position, expected: bool) -> Self {
        Self {
            witness: HealthWitness {
                function_index: function as u8,
                liquidation_loan_to_value: position.liquidation_loan_to_value,
                remaining_debt: position.remaining_debt,
                locked_collateral: position.locked_collateral,
                price: (position.price.price, position.price.scale),
                expected,
            },
        }
    }

    /// The same case under an index that selects no function.
    pub(super) fn unknown_function(mut self) -> Self {
        self.witness.function_index = FUNCTIONS;
        self
    }

    /// The same case expecting the other answer.
    pub(super) fn flipped(mut self) -> Self {
        self.witness.expected = !self.witness.expected;
        self
    }
}

impl DispatchCase for Case {
    type Program = HealthProgram;

    /// A clone of one program per thread, which shares its compilation.
    fn program(&self) -> HealthProgram {
        thread_local! {
            static PROGRAM: HealthProgram = HealthProgram::new(HealthArguments::default());
        }

        PROGRAM.with(Clone::clone)
    }

    fn witness(&self) -> HealthWitness {
        self.witness.clone()
    }
}

/// Writes the SDK's answer into the expected value of `witness`. The SDK answers every case.
pub(super) fn reference(witness: &mut HealthWitness) -> bool {
    let sdk: fn(u64, u64, u64, CollateralPrice) -> bool = match witness.function_index {
        index if index == Function::IsHealthy as u8 => lending_offer::is_healthy,
        index if index == Function::IsLiquidatable as u8 => lending_offer::is_liquidatable,
        _ => return true,
    };
    let (price, scale) = witness.price;

    witness.expected = sdk(
        witness.liquidation_loan_to_value,
        witness.remaining_debt,
        witness.locked_collateral,
        CollateralPrice { price, scale },
    );

    true
}

/// `case` with its expected value from the SDK.
fn referenced(mut case: Case) -> Case {
    reference(&mut case.witness);

    case
}

// 0. is_healthy
pub(super) fn is_healthy(position: Position, expected: bool) -> Case {
    Case::new(Function::IsHealthy, position, expected)
}

pub(super) fn is_healthy_reference(position: Position) -> Case {
    referenced(is_healthy(position, false))
}

// 1. is_liquidatable
pub(super) fn is_liquidatable(position: Position, expected: bool) -> Case {
    Case::new(Function::IsLiquidatable, position, expected)
}

pub(super) fn is_liquidatable_reference(position: Position) -> Case {
    referenced(is_liquidatable(position, false))
}
