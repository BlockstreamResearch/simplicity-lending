use simplex::simplicityhl::elements::AssetId;

use crate::utils::program::SingleSlotStorage;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AssetAuthStorage {
    pub auth_asset_id: AssetId,
}

impl SingleSlotStorage for AssetAuthStorage {
    fn slot(&self) -> [u8; 32] {
        self.auth_asset_id.to_byte_array()
    }
}
