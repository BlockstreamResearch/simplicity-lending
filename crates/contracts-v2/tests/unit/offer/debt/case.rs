use lending_contracts_v2::artifacts::tests::offer::debt::DebtProgram;
use lending_contracts_v2::artifacts::tests::offer::debt::derived_debt::{
    DebtArguments, DebtWitness,
};
use lending_contracts_v2::lending_offer::{
    self, LendingOfferStorage, LendingOfferStorageTuple, SECONDS_PER_YEAR,
};

use crate::offer::samples::pending;
use crate::support::case::DispatchCase;

/// The functions of the test program.
#[derive(Clone, Copy)]
enum Function {
    SecondsPerYear = 0,
    AccumulatedFees = 1,
    InterestStartTime = 2,
    AccruedInterest = 3,
    InterestDue = 4,
    CurrentDebt = 5,
    DebtAt = 6,
}

const FUNCTIONS: u8 = 7;

#[derive(Clone, Debug)]
pub(super) struct Case {
    witness: DebtWitness,
}

impl Case {
    fn new(function: Function, storage: LendingOfferStorageTuple) -> Self {
        Self {
            witness: DebtWitness {
                function_index: function as u8,
                storage,
                remaining_principal: 0,
                interest_rate: 0,
                start_time: 0,
                end_time: 0,
                now: 0,
                interest_due: 0,
                expected_amount: 0,
                expected_debt: (0, 0),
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

    pub(super) fn expect_debt(mut self, interest_due: u64, current_debt: u64) -> Self {
        self.witness.expected_debt = (interest_due, current_debt);
        self
    }

    pub(super) fn expected_amount(&self) -> u64 {
        self.witness.expected_amount
    }

    pub(super) fn expected_debt(&self) -> (u64, u64) {
        self.witness.expected_debt
    }

    /// Whether the SDK computes a result for the case.
    pub(super) fn sdk_accepts(&self) -> bool {
        reference(&mut self.witness.clone())
    }
}

impl DispatchCase for Case {
    type Program = DebtProgram;

    /// A clone of one program per thread, which shares its compilation: compiling the program takes
    /// longer than running a case.
    fn program(&self) -> DebtProgram {
        thread_local! {
            static PROGRAM: DebtProgram = DebtProgram::new(DebtArguments::default());
        }

        PROGRAM.with(Clone::clone)
    }

    fn witness(&self) -> DebtWitness {
        self.witness.clone()
    }
}

/// Writes the SDK's result into the expected values of `witness`, and says whether the SDK computes
/// one.
pub(super) fn reference(witness: &mut DebtWitness) -> bool {
    let storage = LendingOfferStorage::from(witness.storage);

    let amount = match witness.function_index {
        index if index == Function::SecondsPerYear as u8 => Ok(SECONDS_PER_YEAR),
        index if index == Function::AccumulatedFees as u8 => lending_offer::accumulated_fees(
            witness.remaining_principal,
            witness.interest_rate,
            witness.start_time,
            witness.end_time,
        ),
        index if index == Function::InterestStartTime as u8 => Ok(storage.interest_start_time()),
        index if index == Function::AccruedInterest as u8 => storage.accrued_interest(witness.now),
        index if index == Function::InterestDue as u8 => storage.interest_due(witness.now),
        index if index == Function::CurrentDebt as u8 => storage.current_debt(witness.interest_due),
        index if index == Function::DebtAt as u8 => {
            let debt = storage.debt_at(witness.now);

            if let Ok(debt) = debt {
                witness.expected_debt = (debt.interest_due, debt.current_debt);
            }

            return debt.is_ok();
        }
        _ => return true,
    };

    if let Ok(amount) = amount {
        witness.expected_amount = amount;
    }

    amount.is_ok()
}

/// `case` with its expected values from the SDK. They stay as they are where the SDK fails.
fn referenced(mut case: Case) -> Case {
    reference(&mut case.witness);

    case
}

/// A case of `function` on `storage` with nothing else set.
fn on_storage(function: Function, storage: &LendingOfferStorage) -> Case {
    Case::new(function, LendingOfferStorageTuple::from(storage))
}

// 0. seconds_per_year
pub(super) fn seconds_per_year_reference() -> Case {
    referenced(on_storage(Function::SecondsPerYear, &pending()))
}

// 1. get_accumulated_fees
pub(super) fn accumulated_fees(
    remaining_principal: u64,
    interest_rate: u64,
    start_time: u64,
    end_time: u64,
) -> Case {
    let mut case = on_storage(Function::AccumulatedFees, &pending());
    case.witness.remaining_principal = remaining_principal;
    case.witness.interest_rate = interest_rate;
    case.witness.start_time = start_time;
    case.witness.end_time = end_time;

    case
}

pub(super) fn accumulated_fees_reference(
    remaining_principal: u64,
    interest_rate: u64,
    start_time: u64,
    end_time: u64,
) -> Case {
    referenced(accumulated_fees(
        remaining_principal,
        interest_rate,
        start_time,
        end_time,
    ))
}

// 2. interest_start_time
pub(super) fn interest_start_time_reference(storage: &LendingOfferStorage) -> Case {
    referenced(on_storage(Function::InterestStartTime, storage))
}

// 3. accrued_interest
pub(super) fn accrued_interest(storage: LendingOfferStorageTuple, now: u64) -> Case {
    let mut case = Case::new(Function::AccruedInterest, storage);
    case.witness.now = now;

    case
}

pub(super) fn accrued_interest_reference(storage: &LendingOfferStorage, now: u64) -> Case {
    referenced(accrued_interest(
        LendingOfferStorageTuple::from(storage),
        now,
    ))
}

// 4. interest_due
pub(super) fn interest_due(storage: LendingOfferStorageTuple, now: u64) -> Case {
    let mut case = Case::new(Function::InterestDue, storage);
    case.witness.now = now;

    case
}

pub(super) fn interest_due_reference(storage: &LendingOfferStorage, now: u64) -> Case {
    referenced(interest_due(LendingOfferStorageTuple::from(storage), now))
}

// 5. current_debt
pub(super) fn current_debt(storage: LendingOfferStorageTuple, interest_due: u64) -> Case {
    let mut case = Case::new(Function::CurrentDebt, storage);
    case.witness.interest_due = interest_due;

    case
}

pub(super) fn current_debt_reference(storage: &LendingOfferStorage, interest_due: u64) -> Case {
    referenced(current_debt(
        LendingOfferStorageTuple::from(storage),
        interest_due,
    ))
}

// 6. debt_at
pub(super) fn debt_at(storage: LendingOfferStorageTuple, now: u64) -> Case {
    let mut case = Case::new(Function::DebtAt, storage);
    case.witness.now = now;

    case
}

pub(super) fn debt_at_reference(storage: &LendingOfferStorage, now: u64) -> Case {
    referenced(debt_at(LendingOfferStorageTuple::from(storage), now))
}
