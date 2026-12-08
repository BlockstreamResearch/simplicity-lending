use crate::lending_offer::LendingOfferError;

#[derive(thiserror::Error, Debug, Clone, Copy, PartialEq, Eq)]
pub enum LendingAccountError {
    #[error("The collateral and the principal of the account are the same asset")]
    SameCollateralAndPrincipal,

    #[error(transparent)]
    Offer(#[from] LendingOfferError),
}
