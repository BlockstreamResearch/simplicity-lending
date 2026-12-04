use crate::lending_offer::LendingOfferError;
use crate::price_oracle::{PriceFeedData, PriceFeedDataWitness, SignedPrice};

/// One unit of the collateral asset is worth `price / scale` units of the principal asset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CollateralPrice {
    pub price: u64,
    pub scale: u64,
}

impl CollateralPrice {
    /// A `price` quoted with `decimals`, whose scale is `10^decimals`.
    ///
    /// # Errors
    /// Returns [`LendingOfferError::PriceDecimalsTooLarge`] if `10^decimals` does not fit in u64,
    /// where the contract fails.
    pub fn with_decimals(price: u64, decimals: u32) -> Result<Self, LendingOfferError> {
        Ok(Self {
            price,
            scale: price_scale(decimals)?,
        })
    }

    /// The price the oracle published in `data`.
    ///
    /// # Errors
    /// Returns [`LendingOfferError::PriceDecimalsTooLarge`] if `10^decimals` does not fit in u64.
    pub fn from_feed(data: &PriceFeedData) -> Result<Self, LendingOfferError> {
        Self::with_decimals(data.price, data.decimals)
    }
}

/// `10^decimals`, the denominator of a price quoted with `decimals`.
///
/// # Errors
/// Returns [`LendingOfferError::PriceDecimalsTooLarge`] above 19 decimals, whose scale does not fit
/// in u64.
pub fn price_scale(decimals: u32) -> Result<u64, LendingOfferError> {
    10_u64
        .checked_pow(decimals)
        .ok_or(LendingOfferError::PriceDecimalsTooLarge { decimals })
}

/// A [`PriceWitness`] as the offer takes it: (signer, signature, price, Verifier tapleaf hash).
pub type PriceWitnessTuple = ([u8; 32], [u8; 64], PriceFeedDataWitness, [u8; 32]);

/// The collateral price a path checks: the price the oracle signed and the tapleaf hash of the
/// Verifier the transaction spends to check it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PriceWitness {
    pub signed_price: SignedPrice,
    pub verifier_tapleaf_hash: [u8; 32],
}

impl From<&PriceWitness> for PriceWitnessTuple {
    fn from(price: &PriceWitness) -> Self {
        (
            price.signed_price.get_signer(),
            price.signed_price.get_signature(),
            price.signed_price.get_price_witness(),
            price.verifier_tapleaf_hash,
        )
    }
}
