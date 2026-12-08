use simplex::simplicityhl::elements::AssetId;

use crate::artifacts::contracts::account::lending_account::derived_lending_account::LendingAccountArguments;
use crate::artifacts::contracts::offer::lending_offer::LendingOfferProgram;
use crate::lending_offer::{LendingOfferParameters, OfferType};

/// The parameters every account of a protocol deployment shares.
///
/// The assets and the LendingOffer program come from `offer_parameters`, so the account only
/// creates offers that the LendingOffer of the same deployment can spend.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LendingAccountParameters {
    pub offer_parameters: LendingOfferParameters,
}

impl LendingAccountParameters {
    #[must_use]
    pub fn collateral_asset_id(&self) -> AssetId {
        self.offer_parameters.collateral_asset_id
    }

    #[must_use]
    pub fn principal_asset_id(&self) -> AssetId {
        self.offer_parameters.principal_asset_id()
    }

    /// The asset the creator locks in a new offer: the collateral of a borrower offer and the
    /// principal of a lender offer.
    #[must_use]
    pub fn locked_asset_id(&self, offer_type: OfferType) -> AssetId {
        match offer_type {
            OfferType::Borrower => self.collateral_asset_id(),
            OfferType::Lender => self.principal_asset_id(),
        }
    }

    /// The tapleaf hash of the LendingOffer program with `offer_parameters`.
    #[must_use]
    pub fn lending_offer_tapleaf_hash(&self) -> [u8; 32] {
        LendingOfferProgram::new(self.offer_parameters.build_arguments()).get_tapleaf_hash()
    }

    #[must_use]
    pub fn build_arguments(&self) -> LendingAccountArguments {
        LendingAccountArguments {
            collateral_asset_id: self.collateral_asset_id().to_byte_array(),
            principal_asset_id: self.principal_asset_id().to_byte_array(),
            lending_offer_tapleaf_hash: self.lending_offer_tapleaf_hash(),
            script_auth_tapleaf_hash: LendingOfferParameters::script_auth_tapleaf_hash(),
        }
    }
}
