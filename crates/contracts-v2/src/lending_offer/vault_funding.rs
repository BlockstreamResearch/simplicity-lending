use simplex::simplicityhl::elements::AssetId;

use crate::lender_principal_vault::LenderPrincipalVaultStorage;
use crate::lending_offer::LendingOfferError;

/// A payment a spending path makes into the vault of the offer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VaultPayment {
    pub payment_amount: u64,
    /// The part of `payment_amount` that pays interest.
    pub interest_paid: u64,
    /// Whether the vault is finalized after the payment, which happens when the debt is closed.
    pub is_finalized_after: bool,
}

impl VaultPayment {
    /// The storage of the vault after the payment, as the offer checks it: a new vault of
    /// `lender_asset_id` and `lending_offer_asset_id` holding only the payment when there is no
    /// `current_vault`, and `current_vault` with the payment supplied otherwise.
    ///
    /// # Errors
    /// Returns [`LendingOfferError::AccountingOverflow`] if a vault total exceeds u64.
    pub fn funded_vault(
        &self,
        current_vault: Option<LenderPrincipalVaultStorage>,
        lender_asset_id: AssetId,
        lending_offer_asset_id: AssetId,
    ) -> Result<LenderPrincipalVaultStorage, LendingOfferError> {
        current_vault
            .unwrap_or_else(|| {
                LenderPrincipalVaultStorage::new(lender_asset_id, lending_offer_asset_id)
            })
            .with_supply(
                self.payment_amount,
                self.interest_paid,
                self.is_finalized_after,
            )
            .map_err(|_| LendingOfferError::AccountingOverflow)
    }
}
