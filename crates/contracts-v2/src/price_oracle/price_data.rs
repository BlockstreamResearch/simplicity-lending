use crate::utils::preimage::Preimage;

pub const PRICE_FEED_DATA_LEN: usize = 32;

/// Payload the oracle signs under the `OracleNetworkV1/Price` tag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PriceFeedData {
    pub feed_id: u32,
    pub price: u64,
    pub decimals: u32,
    pub received_at: u64,
    pub valid_until: u64,
}

impl PriceFeedData {
    /// The signed bytes: feed_id, decimals, price, received_at and valid_until, big-endian.
    #[must_use]
    pub fn to_bytes(&self) -> [u8; PRICE_FEED_DATA_LEN] {
        Preimage::new()
            .u32(self.feed_id)
            .u32(self.decimals)
            .u64s([self.price, self.received_at, self.valid_until])
            .finish()
    }
}
