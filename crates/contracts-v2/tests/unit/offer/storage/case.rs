use lending_contracts_v2::artifacts::tests::offer::storage::StorageProgram;
use lending_contracts_v2::artifacts::tests::offer::storage::derived_storage::{
    StorageArguments, StorageWitness,
};
use lending_contracts_v2::lending_offer::{LendingOfferStorage, LendingOfferStorageTuple};

use crate::support::case::DispatchCase;

/// The functions of the test program.
#[derive(Clone, Copy)]
enum Function {
    StorageHash = 0,
    CurrentStorage = 1,
    Getters = 2,
    LockedCollateral = 3,
    RemainingPrincipal = 4,
    OfferEndTime = 5,
    WithAcceptance = 6,
    WithRepayment = 7,
}

const FUNCTIONS: u8 = 8;

#[derive(Clone, Debug)]
pub(super) struct Case {
    witness: StorageWitness,
    /// The storage the program holds, for the functions that read it.
    held: Option<LendingOfferStorage>,
}

impl Case {
    fn new(function: Function, storage: LendingOfferStorageTuple) -> Self {
        Self {
            witness: StorageWitness {
                function_index: function as u8,
                storage,
                time: 0,
                repaid_principal: 0,
                collateral_to_unlock: 0,
                unpaid_interest: 0,
                expected_hash: [0; 32],
                expected_amount: 0,
                expected_storage: storage,
            },
            held: None,
        }
    }

    /// The same case under an index that selects no function.
    pub(super) fn unknown_function(mut self) -> Self {
        self.witness.function_index = FUNCTIONS;
        self
    }

    /// The same case with `storage` as the storage the function takes.
    pub(super) fn with_storage(mut self, storage: LendingOfferStorageTuple) -> Self {
        self.witness.storage = storage;
        self
    }

    pub(super) fn expect_hash(mut self, expected_hash: [u8; 32]) -> Self {
        self.witness.expected_hash = expected_hash;
        self
    }

    pub(super) fn expect_amount(mut self, expected_amount: u64) -> Self {
        self.witness.expected_amount = expected_amount;
        self
    }

    pub(super) fn expect_storage(mut self, expected_storage: LendingOfferStorageTuple) -> Self {
        self.witness.expected_storage = expected_storage;
        self
    }

    pub(super) fn expected_amount(&self) -> u64 {
        self.witness.expected_amount
    }

    pub(super) fn expected_storage(&self) -> LendingOfferStorageTuple {
        self.witness.expected_storage
    }

    /// Whether the SDK computes a result for the case.
    pub(super) fn sdk_accepts(&self) -> bool {
        reference(&mut self.witness.clone())
    }
}

impl DispatchCase for Case {
    type Program = StorageProgram;

    /// The program holds the offer storage the way the offer does, when the case has one.
    fn program(&self) -> StorageProgram {
        let program = StorageProgram::new(StorageArguments::default());

        let Some(held) = self.held else {
            return program;
        };

        let mut program = program.with_storage_capacity(LendingOfferStorage::SLOTS);

        for (index, slot) in held.slots().into_iter().enumerate() {
            program.set_storage_at(index, slot);
        }

        program
    }

    fn witness(&self) -> StorageWitness {
        self.witness.clone()
    }
}

/// Writes the SDK's result into the expected values of `witness`, and says whether the SDK computes
/// one. The functions without an expected value always do.
pub(super) fn reference(witness: &mut StorageWitness) -> bool {
    let storage = LendingOfferStorage::from(witness.storage);

    let amount = match witness.function_index {
        index if index == Function::StorageHash as u8 => {
            witness.expected_hash = storage.storage_hash();

            return true;
        }
        index if index == Function::WithAcceptance as u8 => {
            witness.expected_storage =
                LendingOfferStorageTuple::from(&storage.with_acceptance(witness.time));

            return true;
        }
        index if index == Function::WithRepayment as u8 => {
            let next = storage.with_repayment(
                witness.time,
                witness.repaid_principal,
                witness.collateral_to_unlock,
                witness.unpaid_interest,
            );

            if let Ok(next) = next {
                witness.expected_storage = LendingOfferStorageTuple::from(&next);
            }

            return next.is_ok();
        }
        index if index == Function::LockedCollateral as u8 => storage.locked_collateral(),
        index if index == Function::RemainingPrincipal as u8 => storage.remaining_principal(),
        index if index == Function::OfferEndTime as u8 => storage.offer_end_time(),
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

// 0. storage_hash
pub(super) fn storage_hash(storage: LendingOfferStorageTuple, expected_hash: [u8; 32]) -> Case {
    Case::new(Function::StorageHash, storage).expect_hash(expected_hash)
}

pub(super) fn storage_hash_reference(storage: &LendingOfferStorage) -> Case {
    referenced(storage_hash(
        LendingOfferStorageTuple::from(storage),
        [0; 32],
    ))
}

// 1. assert_storage_with_current
/// The program holds `held` and is told it holds the same.
pub(super) fn current_storage(held: &LendingOfferStorage) -> Case {
    Case {
        held: Some(*held),
        ..Case::new(
            Function::CurrentStorage,
            LendingOfferStorageTuple::from(held),
        )
    }
}

// 2. getters
pub(super) fn getters(storage: &LendingOfferStorage) -> Case {
    Case::new(Function::Getters, LendingOfferStorageTuple::from(storage))
}

// 3. get_locked_collateral
pub(super) fn locked_collateral(storage: LendingOfferStorageTuple, expected_amount: u64) -> Case {
    Case::new(Function::LockedCollateral, storage).expect_amount(expected_amount)
}

pub(super) fn locked_collateral_reference(storage: &LendingOfferStorage) -> Case {
    referenced(locked_collateral(
        LendingOfferStorageTuple::from(storage),
        0,
    ))
}

// 4. get_remaining_principal
pub(super) fn remaining_principal(storage: LendingOfferStorageTuple, expected_amount: u64) -> Case {
    Case::new(Function::RemainingPrincipal, storage).expect_amount(expected_amount)
}

pub(super) fn remaining_principal_reference(storage: &LendingOfferStorage) -> Case {
    referenced(remaining_principal(
        LendingOfferStorageTuple::from(storage),
        0,
    ))
}

// 5. get_offer_end_time
pub(super) fn offer_end_time(storage: LendingOfferStorageTuple, expected_amount: u64) -> Case {
    Case::new(Function::OfferEndTime, storage).expect_amount(expected_amount)
}

pub(super) fn offer_end_time_reference(storage: &LendingOfferStorage) -> Case {
    referenced(offer_end_time(LendingOfferStorageTuple::from(storage), 0))
}

// 6. with_acceptance
pub(super) fn with_acceptance(storage: LendingOfferStorageTuple, acceptance_time: u64) -> Case {
    let mut case = Case::new(Function::WithAcceptance, storage);
    case.witness.time = acceptance_time;

    case
}

pub(super) fn with_acceptance_reference(
    storage: &LendingOfferStorage,
    acceptance_time: u64,
) -> Case {
    referenced(with_acceptance(
        LendingOfferStorageTuple::from(storage),
        acceptance_time,
    ))
}

// 7. with_repayment
pub(super) fn with_repayment(
    storage: LendingOfferStorageTuple,
    repayment_time: u64,
    repaid_principal: u64,
    collateral_to_unlock: u64,
    unpaid_interest: u64,
) -> Case {
    let mut case = Case::new(Function::WithRepayment, storage);
    case.witness.time = repayment_time;
    case.witness.repaid_principal = repaid_principal;
    case.witness.collateral_to_unlock = collateral_to_unlock;
    case.witness.unpaid_interest = unpaid_interest;

    case
}

pub(super) fn with_repayment_reference(
    storage: &LendingOfferStorage,
    repayment_time: u64,
    repaid_principal: u64,
    collateral_to_unlock: u64,
    unpaid_interest: u64,
) -> Case {
    referenced(with_repayment(
        LendingOfferStorageTuple::from(storage),
        repayment_time,
        repaid_principal,
        collateral_to_unlock,
        unpaid_interest,
    ))
}
