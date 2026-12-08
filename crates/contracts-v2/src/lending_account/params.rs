use simplex::simplicityhl::elements::AssetId;

use crate::artifacts::contracts::account::lending_account::derived_lending_account::LendingAccountArguments;
use crate::lending_offer::{LendingOfferParameters, OfferType};
use crate::script_auth::ScriptAuth;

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

    /// The arguments of the account whose offers run the LendingOffer program with
    /// `lending_offer_tapleaf_hash`: the tapleaf hash of the
    /// [`LendingOffer::program`](crate::lending_offer::LendingOffer::program) of
    /// `offer_parameters`.
    #[must_use]
    pub fn build_arguments(&self, lending_offer_tapleaf_hash: [u8; 32]) -> LendingAccountArguments {
        LendingAccountArguments {
            collateral_asset_id: self.collateral_asset_id().to_byte_array(),
            principal_asset_id: self.principal_asset_id().to_byte_array(),
            lending_offer_tapleaf_hash,
            script_auth_tapleaf_hash: ScriptAuth::tapleaf_hash(),
        }
    }
}
