use simplex::fuzz::proptest::prelude::{Just, Strategy, any, prop_oneof};
use simplex::simplicityhl::elements::AssetId;

use lending_contracts_v2::lending_offer::{
    LendingOfferStorage, LendingOfferStorageTuple, OfferParties, OfferState, OfferTerms, OfferType,
    SECONDS_PER_YEAR,
};
use lending_contracts_v2::utils::rate::RATE_SCALE;

use crate::support::fuzz;

fn asset(bytes: [u8; 32]) -> AssetId {
    AssetId::from_byte_array(bytes)
}

/// A borrower offer nobody has accepted yet.
pub fn pending() -> LendingOfferStorage {
    LendingOfferStorage::pending(
        OfferTerms {
            offer_type: OfferType::Borrower,
            collateral_amount: 2_000_000,
            principal_amount: 1_000_000,
            offer_duration: 30 * 24 * 60 * 60,
            interest_rate: 500,
            liquidation_loan_to_value: 8_000,
        },
        OfferParties {
            lender_asset_id: asset([0x41; 32]),
            borrower_asset_id: asset([0x51; 32]),
        },
    )
}

/// [`pending`] accepted, nothing repaid yet.
pub fn accepted() -> LendingOfferStorage {
    pending().with_acceptance(1_700_000_000)
}

/// [`accepted`] and partly repaid into the vault.
pub fn repaid() -> LendingOfferStorage {
    accepted()
        .with_repayment(1_700_100_000, 400_000, 800_000, 1_234)
        .expect("the sample repayment fits")
}

/// `storage` with `state` changed by `edit`.
pub fn with_state(
    storage: LendingOfferStorage,
    edit: impl FnOnce(&mut OfferState),
) -> LendingOfferStorage {
    let mut storage = storage;
    edit(&mut storage.state);

    storage
}

/// `storage` with `terms` changed by `edit`.
pub fn with_terms(
    storage: LendingOfferStorage,
    edit: impl FnOnce(&mut OfferTerms),
) -> LendingOfferStorage {
    let mut storage = storage;
    edit(&mut storage.terms);

    storage
}

/// A storage whose fields all differ, so a field read from another position shows.
pub fn distinct() -> LendingOfferStorage {
    LendingOfferStorage {
        state: OfferState {
            is_active: true,
            offer_acceptance_time: 0x0102_0304_0506_0708,
            last_repayment_time: 0x1112_1314_1516_1718,
            unlocked_collateral_amount: 0x2122_2324_2526_2728,
            already_repaid_principal: 0x3132_3334_3536_3738,
            has_vault: false,
            unpaid_interest: 0x4142_4344_4546_4748,
        },
        terms: OfferTerms {
            offer_type: OfferType::Borrower,
            collateral_amount: 0x5152_5354_5556_5758,
            principal_amount: 0x6162_6364_6566_6768,
            offer_duration: 0x7172_7374_7576_7778,
            interest_rate: 0x8182_8384_8586_8788,
            liquidation_loan_to_value: 0x9192_9394_9596_9798,
        },
        parties: OfferParties {
            lender_asset_id: asset([0xa1; 32]),
            borrower_asset_id: asset([0xb1; 32]),
        },
    }
}

/// A storage at the top of every field.
pub fn saturated() -> LendingOfferStorage {
    LendingOfferStorage {
        state: OfferState {
            is_active: true,
            offer_acceptance_time: u64::MAX,
            last_repayment_time: u64::MAX,
            unlocked_collateral_amount: u64::MAX,
            already_repaid_principal: u64::MAX,
            has_vault: true,
            unpaid_interest: u64::MAX,
        },
        terms: OfferTerms {
            offer_type: OfferType::Borrower,
            collateral_amount: u64::MAX,
            principal_amount: u64::MAX,
            offer_duration: u64::MAX,
            interest_rate: u64::MAX,
            liquidation_loan_to_value: u64::MAX,
        },
        parties: OfferParties {
            lender_asset_id: asset([0xff; 32]),
            borrower_asset_id: asset([0xff; 32]),
        },
    }
}

/// `storage` with one field changed, for each field.
pub fn each_field_changed(storage: &LendingOfferStorage) -> Vec<LendingOfferStorage> {
    let changed = |edit: fn(&mut LendingOfferStorage)| {
        let mut other = *storage;
        edit(&mut other);
        other
    };

    vec![
        changed(|other| other.state.is_active ^= true),
        changed(|other| other.state.offer_acceptance_time ^= 1),
        changed(|other| other.state.last_repayment_time ^= 1),
        changed(|other| other.state.unlocked_collateral_amount ^= 1),
        changed(|other| other.state.already_repaid_principal ^= 1),
        changed(|other| other.state.has_vault ^= true),
        changed(|other| other.state.unpaid_interest ^= 1),
        changed(|other| {
            other.terms.offer_type = match other.terms.offer_type {
                OfferType::Borrower => OfferType::Lender,
                OfferType::Lender => OfferType::Borrower,
            };
        }),
        changed(|other| other.terms.collateral_amount ^= 1),
        changed(|other| other.terms.principal_amount ^= 1),
        changed(|other| other.terms.offer_duration ^= 1),
        changed(|other| other.terms.interest_rate ^= 1),
        changed(|other| other.terms.liquidation_loan_to_value ^= 1),
        changed(|other| other.parties.lender_asset_id = flip(other.parties.lender_asset_id)),
        changed(|other| other.parties.borrower_asset_id = flip(other.parties.borrower_asset_id)),
    ]
}

fn flip(asset_id: AssetId) -> AssetId {
    let mut bytes = asset_id.to_byte_array();
    bytes[31] ^= 1;

    asset(bytes)
}

/// A storage with every amount and time near the edges, for fuzz cases.
pub fn storages() -> impl Strategy<Value = LendingOfferStorageTuple> {
    let state = (
        any::<bool>(),
        fuzz::amounts(),
        fuzz::amounts(),
        fuzz::amounts(),
        fuzz::amounts(),
        any::<bool>(),
        fuzz::amounts(),
    );
    let terms = (
        any::<bool>(),
        fuzz::amounts(),
        fuzz::amounts(),
        fuzz::amounts(),
        fuzz::rates(),
        fuzz::rates(),
    );
    let parties = (any::<[u8; 32]>(), any::<[u8; 32]>());

    (state, terms, parties)
}

/// An accepted offer with consistent amounts: the repaid principal and the unlocked collateral are
/// parts of the lent ones, and only a repaid offer has a vault and unpaid interest. The amounts and
/// the rate are mostly realistic and now and then at an edge, for fuzz cases.
pub fn active_storages() -> impl Strategy<Value = LendingOfferStorageTuple> {
    let amounts = || prop_oneof![9 => 1..=1_000_000_000_000u64, 1 => fuzz::amounts()];
    let percents = || 0..=100u64;
    let interest_rates = prop_oneof![9 => 0..=RATE_SCALE, 1 => fuzz::rates()];
    // From the acceptance to the last repayment, 0 when nothing is repaid yet
    let repayment_delays = prop_oneof![1 => Just(0), 3 => 1..=10 * SECONDS_PER_YEAR];
    let unpaid_interests = prop_oneof![9 => 0..=1_000_000_000u64, 1 => fuzz::amounts()];

    (
        (amounts(), percents(), amounts(), percents()),
        (
            interest_rates,
            0..=RATE_SCALE,
            prop_oneof![Just(OfferType::Borrower), Just(OfferType::Lender)],
        ),
        (1_600_000_000..=1_900_000_000u64, repayment_delays),
        unpaid_interests,
        (any::<[u8; 32]>(), any::<[u8; 32]>()),
    )
        .prop_map(
            |(
                (principal_amount, repaid_percent, collateral_amount, unlocked_percent),
                (interest_rate, liquidation_loan_to_value, offer_type),
                (offer_acceptance_time, repayment_delay),
                unpaid_interest,
                (lender_asset_id, borrower_asset_id),
            )| {
                let repaid = repayment_delay != 0;

                let storage = LendingOfferStorage {
                    state: OfferState {
                        is_active: true,
                        offer_acceptance_time,
                        last_repayment_time: if repaid {
                            offer_acceptance_time + repayment_delay
                        } else {
                            0
                        },
                        unlocked_collateral_amount: percent_of(collateral_amount, unlocked_percent),
                        already_repaid_principal: percent_of(principal_amount, repaid_percent),
                        has_vault: repaid,
                        unpaid_interest: if repaid { unpaid_interest } else { 0 },
                    },
                    terms: OfferTerms {
                        offer_type,
                        collateral_amount,
                        principal_amount,
                        offer_duration: SECONDS_PER_YEAR,
                        interest_rate,
                        liquidation_loan_to_value,
                    },
                    parties: OfferParties {
                        lender_asset_id: asset(lender_asset_id),
                        borrower_asset_id: asset(borrower_asset_id),
                    },
                };

                LendingOfferStorageTuple::from(&storage)
            },
        )
}

/// `percent` of `amount`, rounded down.
fn percent_of(amount: u64, percent: u64) -> u64 {
    u64::try_from(u128::from(amount) * u128::from(percent) / 100).expect("a part fits u64")
}
