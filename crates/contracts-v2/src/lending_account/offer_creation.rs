use crate::lending_offer::OfferTerms;

/// The terms of a new offer as the account takes them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OfferCreationParams {
    /// The amount the counterparty provides on acceptance: the principal of a borrower offer and
    /// the collateral of a lender offer.
    pub requested_amount: u64,
    pub offer_duration: u64,
    pub interest_rate: u64,
    pub liquidation_loan_to_value: u64,
}

impl From<&OfferTerms> for OfferCreationParams {
    fn from(terms: &OfferTerms) -> Self {
        Self {
            requested_amount: terms.requested_amount(),
            offer_duration: terms.offer_duration,
            interest_rate: terms.interest_rate,
            liquidation_loan_to_value: terms.liquidation_loan_to_value,
        }
    }
}

/// [`OfferCreationParams`] as the contract takes it: (requested_amount, offer_duration,
/// interest_rate, liquidation_loan_to_value).
pub type OfferCreationParamsTuple = (u64, u64, u64, u64);

impl From<&OfferCreationParams> for OfferCreationParamsTuple {
    fn from(params: &OfferCreationParams) -> Self {
        (
            params.requested_amount,
            params.offer_duration,
            params.interest_rate,
            params.liquidation_loan_to_value,
        )
    }
}

impl From<OfferCreationParamsTuple> for OfferCreationParams {
    fn from(
        (requested_amount, offer_duration, interest_rate, liquidation_loan_to_value): OfferCreationParamsTuple,
    ) -> Self {
        Self {
            requested_amount,
            offer_duration,
            interest_rate,
            liquidation_loan_to_value,
        }
    }
}
