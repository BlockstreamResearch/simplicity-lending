use lending_contracts_v2::artifacts::tests::account::offer_creation::OfferCreationProgram;
use lending_contracts_v2::artifacts::tests::account::offer_creation::derived_offer_creation::{
    OfferCreationArguments, OfferCreationWitness,
};
use lending_contracts_v2::lending_offer::{OfferTerms, OfferType};

use crate::support::case::DispatchCase;

/// The functions of the test program.
#[derive(Clone, Copy)]
enum Function {
    MaxOfferDuration = 0,
    ServiceableTerms = 1,
}

const FUNCTIONS: u8 = 2;

#[derive(Clone, Debug)]
pub(super) struct Case {
    witness: OfferCreationWitness,
}

impl Case {
    fn new(function: Function) -> Self {
        Self {
            witness: OfferCreationWitness {
                function_index: function as u8,
                principal_amount: 0,
                offer_duration: 0,
                interest_rate: 0,
                expected_amount: 0,
            },
        }
    }

    /// The same case under an index that selects no function.
    pub(super) fn unknown_function(mut self) -> Self {
        self.witness.function_index = FUNCTIONS;
        self
    }

    pub(super) fn expect_amount(mut self, expected_amount: u64) -> Self {
        self.witness.expected_amount = expected_amount;
        self
    }

    pub(super) fn expected_amount(&self) -> u64 {
        self.witness.expected_amount
    }

    /// Whether the SDK accepts the case.
    pub(super) fn sdk_accepts(&self) -> bool {
        reference(&mut self.witness.clone())
    }
}

impl DispatchCase for Case {
    type Program = OfferCreationProgram;

    /// A clone of one program per thread, which shares its compilation: compiling the program takes
    /// longer than running a case.
    fn program(&self) -> OfferCreationProgram {
        thread_local! {
            static PROGRAM: OfferCreationProgram =
                OfferCreationProgram::new(OfferCreationArguments::default());
        }

        PROGRAM.with(Clone::clone)
    }

    fn witness(&self) -> OfferCreationWitness {
        self.witness.clone()
    }
}

/// Writes the SDK's result into the expected values of `witness`, and says whether the SDK accepts
/// it.
pub(super) fn reference(witness: &mut OfferCreationWitness) -> bool {
    match witness.function_index {
        index if index == Function::MaxOfferDuration as u8 => {
            witness.expected_amount = OfferTerms::MAX_OFFER_DURATION;

            true
        }
        index if index == Function::ServiceableTerms as u8 => {
            // The check reads only the principal, the duration and the rate
            let terms = OfferTerms {
                offer_type: OfferType::Borrower,
                collateral_amount: 1,
                principal_amount: witness.principal_amount,
                offer_duration: witness.offer_duration,
                interest_rate: witness.interest_rate,
                liquidation_loan_to_value: 1,
            };

            terms.check_serviceable().is_ok()
        }
        _ => true,
    }
}

// 0. max_offer_duration
pub(super) fn max_offer_duration_reference() -> Case {
    let mut case = Case::new(Function::MaxOfferDuration);
    reference(&mut case.witness);

    case
}

// 1. assert_serviceable_terms
pub(super) fn serviceable_terms(
    principal_amount: u64,
    offer_duration: u64,
    interest_rate: u64,
) -> Case {
    let mut case = Case::new(Function::ServiceableTerms);
    case.witness.principal_amount = principal_amount;
    case.witness.offer_duration = offer_duration;
    case.witness.interest_rate = interest_rate;

    case
}
