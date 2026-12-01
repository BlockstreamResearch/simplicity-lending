use simplex::either::Either::{Left, Right};

use crate::artifacts::contracts::offer::lending_offer::derived_lending_offer::LendingOfferWitness;

use crate::lender_principal_vault::{
    LenderPrincipalVaultStorage, LenderPrincipalVaultStorageTuple,
};
use crate::lending_offer::{LendingOfferStorage, PriceWitness, PriceWitnessTuple};

/// A spending path of the offer with the values it takes.
///
/// `current_vault` is the storage of the vault the transaction spends, or `None` when the offer
/// has no vault yet. Every path has fixed input and output positions, see
/// [`layout`](crate::lending_offer::layout), so no path takes indices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LendingOfferWitnessBranch {
    Accept {
        price: PriceWitness,
    },
    Cancel,
    PartialRepayment {
        price: PriceWitness,
        collateral_to_unlock: u64,
        principal_to_repay: u64,
        current_vault: Option<LenderPrincipalVaultStorage>,
    },
    FinalRepayment {
        current_vault: Option<LenderPrincipalVaultStorage>,
    },
    LenderLiquidation {
        current_vault: Option<LenderPrincipalVaultStorage>,
    },
    ThirdPartyLiquidation {
        price: PriceWitness,
        current_vault: Option<LenderPrincipalVaultStorage>,
    },
}

impl LendingOfferWitnessBranch {
    /// The witness that takes this path and reveals `storage`, the state of the spent offer.
    #[must_use]
    pub fn build_witness(&self, storage: &LendingOfferStorage) -> LendingOfferWitness {
        let path = match *self {
            Self::Accept { price } => Left(Left(PriceWitnessTuple::from(&price))),
            Self::Cancel => Left(Right(())),
            Self::PartialRepayment {
                price,
                collateral_to_unlock,
                principal_to_repay,
                current_vault,
            } => Right(Left(Left((
                PriceWitnessTuple::from(&price),
                collateral_to_unlock,
                principal_to_repay,
                current_vault
                    .as_ref()
                    .map(LenderPrincipalVaultStorageTuple::from),
            )))),
            Self::FinalRepayment { current_vault } => Right(Left(Right(
                current_vault
                    .as_ref()
                    .map(LenderPrincipalVaultStorageTuple::from),
            ))),
            Self::LenderLiquidation { current_vault } => Right(Right(Left(
                current_vault
                    .as_ref()
                    .map(LenderPrincipalVaultStorageTuple::from),
            ))),
            Self::ThirdPartyLiquidation {
                price,
                current_vault,
            } => Right(Right(Right((
                PriceWitnessTuple::from(&price),
                current_vault
                    .as_ref()
                    .map(LenderPrincipalVaultStorageTuple::from),
            )))),
        };

        LendingOfferWitness {
            state: (&storage.state).into(),
            terms: (&storage.terms).into(),
            parties: (&storage.parties).into(),
            path,
        }
    }
}
