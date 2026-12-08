use simplex::simplicityhl::elements::AssetId;
use simplex::simplicityhl::elements::hashes::sha256;

use crate::artifacts::contracts::offer::lending_offer::LendingOfferProgram;

use crate::lending_offer::{LendingOfferError, OfferType, accumulated_fees};
use crate::utils::storage::set_storage_slots;

/// The fields that change over the life of the offer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OfferState {
    pub is_active: bool,
    pub offer_acceptance_time: u64,
    pub last_repayment_time: u64,
    pub unlocked_collateral_amount: u64,
    pub already_repaid_principal: u64,
    pub has_vault: bool,
    pub unpaid_interest: u64,
}

impl OfferState {
    /// The state of an offer nobody has accepted yet.
    pub const PENDING: Self = Self {
        is_active: false,
        offer_acceptance_time: 0,
        last_repayment_time: 0,
        unlocked_collateral_amount: 0,
        already_repaid_principal: 0,
        has_vault: false,
        unpaid_interest: 0,
    };
}

/// The terms both parties agree to when the offer is created.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OfferTerms {
    pub offer_type: OfferType,
    pub collateral_amount: u64,
    pub principal_amount: u64,
    pub offer_duration: u64,
    pub interest_rate: u64,
    pub liquidation_loan_to_value: u64,
}

/// The NFTs of the lender and of the borrower.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OfferParties {
    pub lender_asset_id: AssetId,
    pub borrower_asset_id: AssetId,
}

impl OfferTerms {
    /// The longest offer duration, in seconds: about 136 years. The end of the term of every offer
    /// then fits in u64.
    pub const MAX_OFFER_DURATION: u64 = u32::MAX as u64;

    /// The amount the counterparty provides on acceptance: the principal of a borrower offer and
    /// the collateral of a lender offer.
    #[must_use]
    pub fn requested_amount(&self) -> u64 {
        match self.offer_type {
            OfferType::Borrower => self.principal_amount,
            OfferType::Lender => self.collateral_amount,
        }
    }

    /// The amount the creator locks in the offer: the collateral of a borrower offer and the
    /// principal of a lender offer.
    #[must_use]
    pub fn locked_amount(&self) -> u64 {
        match self.offer_type {
            OfferType::Borrower => self.collateral_amount,
            OfferType::Lender => self.principal_amount,
        }
    }

    /// Checks the terms as the lending account does when it creates the offer: the amounts, the
    /// duration and the liquidation loan to value are above 0, the duration is at most
    /// [`Self::MAX_OFFER_DURATION`] and the debt over the whole term fits in u64.
    ///
    /// # Errors
    /// Returns the first check that fails.
    pub fn check_creation(&self) -> Result<(), LendingOfferError> {
        for (term, value) in [
            ("collateral amount", self.collateral_amount),
            ("principal amount", self.principal_amount),
            ("offer duration", self.offer_duration),
            ("liquidation loan to value", self.liquidation_loan_to_value),
        ] {
            if value == 0 {
                return Err(LendingOfferError::ZeroTerm { term });
            }
        }

        if self.offer_duration > Self::MAX_OFFER_DURATION {
            return Err(LendingOfferError::OfferDurationTooLong {
                duration: self.offer_duration,
                max: Self::MAX_OFFER_DURATION,
            });
        }

        accumulated_fees(
            self.principal_amount,
            self.interest_rate,
            0,
            self.offer_duration,
        )
        .ok()
        .and_then(|interest| self.principal_amount.checked_add(interest))
        .ok_or(LendingOfferError::FullTermDebtOverflow)?;

        Ok(())
    }
}

impl OfferParties {
    /// The parties of an offer that the holder of `creator_asset_id` creates and the holder of
    /// `counterparty_asset_id` accepts: the creator is the borrower of a borrower offer and the
    /// lender of a lender offer.
    #[must_use]
    pub fn from_roles(
        offer_type: OfferType,
        creator_asset_id: AssetId,
        counterparty_asset_id: AssetId,
    ) -> Self {
        match offer_type {
            OfferType::Borrower => Self {
                lender_asset_id: counterparty_asset_id,
                borrower_asset_id: creator_asset_id,
            },
            OfferType::Lender => Self {
                lender_asset_id: creator_asset_id,
                borrower_asset_id: counterparty_asset_id,
            },
        }
    }
}

/// [`OfferState`] as the contract takes it: (is_active, offer_acceptance_time,
/// last_repayment_time, unlocked_collateral_amount, already_repaid_principal, has_vault,
/// unpaid_interest).
pub type OfferStateTuple = (bool, u64, u64, u64, u64, bool, u64);

/// [`OfferTerms`] as the contract takes it: (is_borrower_offer, collateral_amount,
/// principal_amount, offer_duration, interest_rate, liquidation_loan_to_value).
pub type OfferTermsTuple = (bool, u64, u64, u64, u64, u64);

/// [`OfferParties`] as the contract takes it: (lender_asset_id, borrower_asset_id).
pub type OfferPartiesTuple = ([u8; 32], [u8; 32]);

/// [`LendingOfferStorage`] in the `OfferStorage` form the contract takes it in: (state, terms,
/// parties).
pub type LendingOfferStorageTuple = (OfferStateTuple, OfferTermsTuple, OfferPartiesTuple);

/// The offer state. The contract keeps only its hash in the single storage slot and takes the
/// fields from the witness.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LendingOfferStorage {
    pub state: OfferState,
    pub terms: OfferTerms,
    pub parties: OfferParties,
}

impl LendingOfferStorage {
    pub const SLOTS: usize = 1;

    const PREIMAGE_LEN: usize = 147;

    /// An offer with `terms` between `parties` that nobody has accepted yet.
    #[must_use]
    pub fn pending(terms: OfferTerms, parties: OfferParties) -> Self {
        Self {
            state: OfferState::PENDING,
            terms,
            parties,
        }
    }

    /// SHA256 of the fields concatenated in the storage order: is_active, is_borrower_offer,
    /// offer_acceptance_time, last_repayment_time, unlocked_collateral_amount,
    /// already_repaid_principal, collateral_amount, principal_amount, offer_duration,
    /// interest_rate, liquidation_loan_to_value, has_vault, unpaid_interest, lender_asset_id,
    /// borrower_asset_id.
    ///
    /// A bool is one byte (0 or 1), a u64 is 8 bytes big-endian and an asset id is 32 bytes.
    #[must_use]
    pub fn storage_hash(&self) -> [u8; 32] {
        let state = &self.state;
        let terms = &self.terms;

        let mut bytes = Vec::with_capacity(Self::PREIMAGE_LEN);

        bytes.push(u8::from(state.is_active));
        bytes.push(u8::from(terms.offer_type.is_borrower_offer()));

        for amount in [
            state.offer_acceptance_time,
            state.last_repayment_time,
            state.unlocked_collateral_amount,
            state.already_repaid_principal,
            terms.collateral_amount,
            terms.principal_amount,
            terms.offer_duration,
            terms.interest_rate,
            terms.liquidation_loan_to_value,
        ] {
            bytes.extend(amount.to_be_bytes());
        }

        bytes.push(u8::from(state.has_vault));
        bytes.extend(state.unpaid_interest.to_be_bytes());

        bytes.extend(self.parties.lender_asset_id.to_byte_array());
        bytes.extend(self.parties.borrower_asset_id.to_byte_array());

        sha256::Hash::hash(&bytes).to_byte_array()
    }

    #[must_use]
    pub fn slots(&self) -> [[u8; 32]; Self::SLOTS] {
        [self.storage_hash()]
    }

    // Derived values

    /// The collateral still locked in the offer.
    ///
    /// # Errors
    /// Returns [`LendingOfferError::AccountingOverflow`] if the state is inconsistent.
    pub fn locked_collateral(&self) -> Result<u64, LendingOfferError> {
        self.terms
            .collateral_amount
            .checked_sub(self.state.unlocked_collateral_amount)
            .ok_or(LendingOfferError::AccountingOverflow)
    }

    /// The principal the borrower has not repaid yet.
    ///
    /// # Errors
    /// Returns [`LendingOfferError::AccountingOverflow`] if the state is inconsistent.
    pub fn remaining_principal(&self) -> Result<u64, LendingOfferError> {
        self.terms
            .principal_amount
            .checked_sub(self.state.already_repaid_principal)
            .ok_or(LendingOfferError::AccountingOverflow)
    }

    /// The end of the offer term: the acceptance time plus the offer duration.
    ///
    /// # Errors
    /// Returns [`LendingOfferError::AccountingOverflow`] if the end time exceeds u64.
    pub fn offer_end_time(&self) -> Result<u64, LendingOfferError> {
        self.state
            .offer_acceptance_time
            .checked_add(self.terms.offer_duration)
            .ok_or(LendingOfferError::AccountingOverflow)
    }

    // Transitions

    /// The offer becomes active at `acceptance_time`.
    #[must_use]
    pub fn with_acceptance(&self, acceptance_time: u64) -> Self {
        Self {
            state: OfferState {
                is_active: true,
                offer_acceptance_time: acceptance_time,
                ..self.state
            },
            ..*self
        }
    }

    /// A partial repayment at `repayment_time`: `repaid_principal` more principal is repaid,
    /// `collateral_to_unlock` more collateral is unlocked, `unpaid_interest` is left unpaid and the
    /// payment went to the vault.
    ///
    /// # Errors
    /// Returns [`LendingOfferError::AccountingOverflow`] if a total exceeds u64.
    pub fn with_repayment(
        &self,
        repayment_time: u64,
        repaid_principal: u64,
        collateral_to_unlock: u64,
        unpaid_interest: u64,
    ) -> Result<Self, LendingOfferError> {
        Ok(Self {
            state: OfferState {
                last_repayment_time: repayment_time,
                unlocked_collateral_amount: checked_add(
                    self.state.unlocked_collateral_amount,
                    collateral_to_unlock,
                )?,
                already_repaid_principal: checked_add(
                    self.state.already_repaid_principal,
                    repaid_principal,
                )?,
                has_vault: true,
                unpaid_interest,
                ..self.state
            },
            ..*self
        })
    }

    pub(crate) fn apply(&self, program: &mut LendingOfferProgram) {
        set_storage_slots(program, &self.slots());
    }
}

impl From<&OfferState> for OfferStateTuple {
    fn from(state: &OfferState) -> Self {
        (
            state.is_active,
            state.offer_acceptance_time,
            state.last_repayment_time,
            state.unlocked_collateral_amount,
            state.already_repaid_principal,
            state.has_vault,
            state.unpaid_interest,
        )
    }
}

impl From<&OfferTerms> for OfferTermsTuple {
    fn from(terms: &OfferTerms) -> Self {
        (
            terms.offer_type.is_borrower_offer(),
            terms.collateral_amount,
            terms.principal_amount,
            terms.offer_duration,
            terms.interest_rate,
            terms.liquidation_loan_to_value,
        )
    }
}

impl From<&OfferParties> for OfferPartiesTuple {
    fn from(parties: &OfferParties) -> Self {
        (
            parties.lender_asset_id.to_byte_array(),
            parties.borrower_asset_id.to_byte_array(),
        )
    }
}

impl From<&LendingOfferStorage> for LendingOfferStorageTuple {
    fn from(storage: &LendingOfferStorage) -> Self {
        (
            (&storage.state).into(),
            (&storage.terms).into(),
            (&storage.parties).into(),
        )
    }
}

impl From<OfferStateTuple> for OfferState {
    fn from(state: OfferStateTuple) -> Self {
        let (
            is_active,
            offer_acceptance_time,
            last_repayment_time,
            unlocked_collateral_amount,
            already_repaid_principal,
            has_vault,
            unpaid_interest,
        ) = state;

        Self {
            is_active,
            offer_acceptance_time,
            last_repayment_time,
            unlocked_collateral_amount,
            already_repaid_principal,
            has_vault,
            unpaid_interest,
        }
    }
}

impl From<OfferTermsTuple> for OfferTerms {
    fn from(terms: OfferTermsTuple) -> Self {
        let (
            is_borrower_offer,
            collateral_amount,
            principal_amount,
            offer_duration,
            interest_rate,
            liquidation_loan_to_value,
        ) = terms;

        Self {
            offer_type: OfferType::from_is_borrower_offer(is_borrower_offer),
            collateral_amount,
            principal_amount,
            offer_duration,
            interest_rate,
            liquidation_loan_to_value,
        }
    }
}

impl From<OfferPartiesTuple> for OfferParties {
    fn from(parties: OfferPartiesTuple) -> Self {
        let (lender_asset_id, borrower_asset_id) = parties;

        Self {
            lender_asset_id: AssetId::from_byte_array(lender_asset_id),
            borrower_asset_id: AssetId::from_byte_array(borrower_asset_id),
        }
    }
}

impl From<LendingOfferStorageTuple> for LendingOfferStorage {
    fn from(storage: LendingOfferStorageTuple) -> Self {
        let (state, terms, parties) = storage;

        Self {
            state: state.into(),
            terms: terms.into(),
            parties: parties.into(),
        }
    }
}

fn checked_add(a: u64, b: u64) -> Result<u64, LendingOfferError> {
    a.checked_add(b)
        .ok_or(LendingOfferError::AccountingOverflow)
}
