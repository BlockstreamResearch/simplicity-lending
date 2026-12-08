use simplex::either::Either::{Left, Right};

use crate::artifacts::contracts::account::lending_account::derived_lending_account::LendingAccountWitness;
use crate::lending_account::OfferCreationParams;
use crate::lending_offer::{OfferTerms, OfferType};

/// A spending path of the account with the values it takes. Every path has fixed input and
/// output positions, see [`layout`](crate::lending_account::layout), so no path takes indices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LendingAccountWitnessBranch {
    BorrowerOfferCreation { params: OfferCreationParams },
    LenderOfferCreation { params: OfferCreationParams },
}

/// The path that creates the offer with the terms.
impl From<&OfferTerms> for LendingAccountWitnessBranch {
    fn from(terms: &OfferTerms) -> Self {
        let params = OfferCreationParams::from(terms);

        match terms.offer_type {
            OfferType::Borrower => Self::BorrowerOfferCreation { params },
            OfferType::Lender => Self::LenderOfferCreation { params },
        }
    }
}

impl LendingAccountWitnessBranch {
    #[must_use]
    pub fn build_witness(&self) -> LendingAccountWitness {
        let path = match self {
            Self::BorrowerOfferCreation { params } => Left(params.into()),
            Self::LenderOfferCreation { params } => Right(params.into()),
        };

        LendingAccountWitness { path }
    }
}
