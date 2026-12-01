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
        let mut bytes = [0; PRICE_FEED_DATA_LEN];

        bytes[0..4].copy_from_slice(&self.feed_id.to_be_bytes());
        bytes[4..8].copy_from_slice(&self.decimals.to_be_bytes());
        bytes[8..16].copy_from_slice(&self.price.to_be_bytes());
        bytes[16..24].copy_from_slice(&self.received_at.to_be_bytes());
        bytes[24..32].copy_from_slice(&self.valid_until.to_be_bytes());

        bytes
    }
}
