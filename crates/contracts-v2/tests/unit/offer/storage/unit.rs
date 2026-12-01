use lending_contracts_v2::lending_offer::{
    LendingOfferStorage, LendingOfferStorageTuple, OfferState, OfferTerms,
};

use crate::offer::samples::{distinct, each_field_changed, pending, repaid, saturated};
use crate::support::case::DispatchCase;
use crate::support::expect::Rejection::{Assertion, PrunedBranch};

use super::case::{self, Case};

/// The program accepts the SDK's value, and rejects any other.
#[track_caller]
fn assert_amount_matches_sdk(case: Case) {
    assert!(case.sdk_accepts());

    case.accepts();

    let expected_amount = case.expected_amount();

    for other in [
        expected_amount.wrapping_add(1),
        expected_amount.wrapping_sub(1),
    ] {
        case.clone().expect_amount(other).rejects(Assertion);
    }
}

/// The program accepts the SDK's storage after the transition, and rejects it with any field
/// changed.
#[track_caller]
fn assert_transition_matches_sdk(case: Case) {
    assert!(case.sdk_accepts());

    case.accepts();

    for other in each_field_changed(&LendingOfferStorage::from(case.expected_storage())) {
        case.clone()
            .expect_storage(LendingOfferStorageTuple::from(&other))
            .rejects(Assertion);
    }
}

/// The SDK fails on the case, and the program rejects it on the overflow.
#[track_caller]
fn assert_overflows(case: Case) {
    assert!(!case.sdk_accepts());

    case.rejects(PrunedBranch);
}

/// `storage` with `state` changed by `edit`.
fn with_state(
    storage: LendingOfferStorage,
    edit: impl FnOnce(&mut OfferState),
) -> LendingOfferStorage {
    let mut storage = storage;
    edit(&mut storage.state);

    storage
}

/// `storage` with `terms` changed by `edit`.
fn with_terms(
    storage: LendingOfferStorage,
    edit: impl FnOnce(&mut OfferTerms),
) -> LendingOfferStorage {
    let mut storage = storage;
    edit(&mut storage.terms);

    storage
}

#[test]
fn rejects_unknown_function() {
    case::getters(&distinct())
        .unknown_function()
        .rejects(Assertion);
}

// 0. storage_hash
#[test]
fn storage_hash_matches_sdk() {
    for storage in [pending(), repaid(), distinct(), saturated()] {
        let mut other = storage.storage_hash();
        other[0] ^= 1;

        case::storage_hash_reference(&storage).accepts();
        case::storage_hash_reference(&storage)
            .expect_hash(other)
            .rejects(Assertion);
    }
}

#[test]
fn storage_hash_covers_every_field() {
    let storage = distinct();

    for other in each_field_changed(&storage) {
        case::storage_hash_reference(&storage)
            .with_storage(LendingOfferStorageTuple::from(&other))
            .rejects(Assertion);
    }
}

// 1. assert_storage_with_current
/// The SDK's storage slot gives the script the program checks the claimed storage against.
#[test]
fn current_storage_matches_sdk_slots() {
    for storage in [pending(), repaid(), distinct(), saturated()] {
        case::current_storage(&storage).accepts();

        for other in each_field_changed(&storage) {
            case::current_storage(&storage)
                .with_storage(LendingOfferStorageTuple::from(&other))
                .rejects(Assertion);
        }
    }
}

// 2. getters
#[test]
fn getters_return_their_fields() {
    case::getters(&distinct()).accepts();
}

// 3. get_locked_collateral
#[test]
fn locked_collateral_matches_sdk() {
    for storage in [
        pending(),
        repaid(),
        // All of the collateral is unlocked
        with_state(repaid(), |state| {
            state.unlocked_collateral_amount = repaid().terms.collateral_amount;
        }),
        saturated(),
    ] {
        assert_amount_matches_sdk(case::locked_collateral_reference(&storage));
    }
}

#[test]
fn locked_collateral_rejects_underflow() {
    let storage = with_state(repaid(), |state| {
        state.unlocked_collateral_amount = repaid().terms.collateral_amount + 1;
    });

    assert_overflows(case::locked_collateral(
        LendingOfferStorageTuple::from(&storage),
        0,
    ));
}

// 4. get_remaining_principal
#[test]
fn remaining_principal_matches_sdk() {
    for storage in [
        pending(),
        repaid(),
        // All of the principal is repaid
        with_state(repaid(), |state| {
            state.already_repaid_principal = repaid().terms.principal_amount;
        }),
        saturated(),
    ] {
        assert_amount_matches_sdk(case::remaining_principal_reference(&storage));
    }
}

#[test]
fn remaining_principal_rejects_underflow() {
    let storage = with_state(repaid(), |state| {
        state.already_repaid_principal = repaid().terms.principal_amount + 1;
    });

    assert_overflows(case::remaining_principal(
        LendingOfferStorageTuple::from(&storage),
        0,
    ));
}

// 5. get_offer_end_time
#[test]
fn offer_end_time_matches_sdk() {
    for storage in [
        pending(),
        repaid(),
        // The end reaches the top of u64
        with_terms(repaid(), |terms| {
            terms.offer_duration = u64::MAX - repaid().state.offer_acceptance_time;
        }),
    ] {
        assert_amount_matches_sdk(case::offer_end_time_reference(&storage));
    }
}

#[test]
fn offer_end_time_rejects_overflow() {
    let storage = with_terms(repaid(), |terms| {
        terms.offer_duration = u64::MAX - repaid().state.offer_acceptance_time + 1;
    });

    assert_overflows(case::offer_end_time(
        LendingOfferStorageTuple::from(&storage),
        0,
    ));
}

// 6. with_acceptance
#[test]
fn with_acceptance_matches_sdk() {
    for (storage, acceptance_time) in [
        (pending(), 1_700_000_000),
        (pending(), 0),
        (pending(), u64::MAX),
        // Only the activity and the acceptance time change
        (distinct(), 7),
    ] {
        assert_transition_matches_sdk(case::with_acceptance_reference(&storage, acceptance_time));
    }
}

// 7. with_repayment
#[test]
fn with_repayment_matches_sdk() {
    let accepted = pending().with_acceptance(1_700_000_000);

    for (storage, repayment_time, repaid_principal, collateral_to_unlock, unpaid_interest) in [
        // The first repayment creates the vault
        (accepted, 1_700_100_000, 400_000, 800_000, 1_234),
        (repaid(), 1_700_200_000, 100_000, 200_000, 0),
        (accepted, 0, 0, 0, u64::MAX),
        // Keeps the other fields as they are
        (distinct(), 9, 5, 3, 1),
        // The totals reach the top of u64
        (
            with_state(accepted, |state| {
                state.unlocked_collateral_amount = u64::MAX - 1;
                state.already_repaid_principal = u64::MAX - 1;
            }),
            u64::MAX,
            1,
            1,
            0,
        ),
    ] {
        assert_transition_matches_sdk(case::with_repayment_reference(
            &storage,
            repayment_time,
            repaid_principal,
            collateral_to_unlock,
            unpaid_interest,
        ));
    }
}

#[test]
fn with_repayment_rejects_overflow() {
    let storage = LendingOfferStorageTuple::from(&with_state(repaid(), |state| {
        state.unlocked_collateral_amount = u64::MAX;
        state.already_repaid_principal = u64::MAX;
    }));

    assert_overflows(case::with_repayment(storage, 0, 1, 0, 0));
    assert_overflows(case::with_repayment(storage, 0, 0, 1, 0));
}
