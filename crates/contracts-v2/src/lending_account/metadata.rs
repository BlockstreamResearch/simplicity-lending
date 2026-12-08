use simplex::simplicityhl::elements::Script;

use crate::lending_account::OfferCreationParams;
use crate::lending_offer::{OfferTerms, OfferType};
use crate::utils::preimage::Preimage;

/// The length of the offer metadata: the contract ID, the offer type and four u64 terms.
pub const METADATA_LEN: usize = 37;

/// The contract ID: the first 4 bytes of `tapleaf_hash`.
#[must_use]
pub fn contract_id(tapleaf_hash: [u8; 32]) -> [u8; 4] {
    [
        tapleaf_hash[0],
        tapleaf_hash[1],
        tapleaf_hash[2],
        tapleaf_hash[3],
    ]
}

/// The metadata a new offer carries in an OP_RETURN output.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OfferMetadata {
    pub contract_id: [u8; 4],
    pub offer_type: OfferType,
    pub params: OfferCreationParams,
}

impl OfferMetadata {
    /// The metadata of an offer with `terms` for the LendingOffer with `lending_offer_tapleaf_hash`.
    #[must_use]
    pub fn new(lending_offer_tapleaf_hash: [u8; 32], terms: &OfferTerms) -> Self {
        Self {
            contract_id: contract_id(lending_offer_tapleaf_hash),
            offer_type: terms.offer_type,
            params: OfferCreationParams::from(terms),
        }
    }

    /// The contract ID (4 bytes), the offer type (1 byte, 1 for a borrower offer) and the
    /// requested amount, offer duration, interest rate and liquidation loan to value (8 bytes
    /// big-endian each).
    #[must_use]
    pub fn to_bytes(&self) -> [u8; METADATA_LEN] {
        Preimage::new()
            .bytes(&self.contract_id)
            .bool(self.offer_type.is_borrower_offer())
            .u64s([
                self.params.requested_amount,
                self.params.offer_duration,
                self.params.interest_rate,
                self.params.liquidation_loan_to_value,
            ])
            .finish()
    }

    /// The script of the metadata output: `OP_RETURN` followed by one push of the metadata.
    #[must_use]
    pub fn script(&self) -> Script {
        Script::new_op_return(&self.to_bytes())
    }
}
