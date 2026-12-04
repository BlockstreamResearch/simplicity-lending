use simplex::simplicityhl::elements::AssetId;
use simplex::simplicityhl::elements::hashes::sha256;

use crate::artifacts::contracts::vault::lender_principal_vault::LenderPrincipalVaultProgram;
use crate::lender_principal_vault::LenderPrincipalVaultError;
use crate::utils::rate::apply_rate;
use crate::utils::storage::set_storage_slots;

/// [`LenderPrincipalVaultStorage`] in the `VaultStorage` form other contracts take it in:
/// (is_finalized, supplied_amount, supplied_fee, withdrawn_amount, withdrawn_protocol_fee,
/// lender_asset_id, lending_offer_asset_id).
pub type LenderPrincipalVaultStorageTuple = (bool, u64, u64, u64, u64, [u8; 32], [u8; 32]);

/// The vault state. The contract keeps only its hash in the single storage slot and takes the
/// fields from the witness.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LenderPrincipalVaultStorage {
    pub is_finalized: bool,
    pub supplied_amount: u64,
    pub supplied_fee: u64,
    pub withdrawn_amount: u64,
    pub withdrawn_protocol_fee: u64,
    pub lender_asset_id: AssetId,
    pub lending_offer_asset_id: AssetId,
}

impl LenderPrincipalVaultStorage {
    pub const SLOTS: usize = 1;

    /// The length of the hashed preimage: `is_finalized`, four amounts and two asset ids.
    const PREIMAGE_LEN: usize = 97;

    /// A vault nothing was supplied to yet.
    #[must_use]
    pub fn new(lender_asset_id: AssetId, lending_offer_asset_id: AssetId) -> Self {
        Self {
            is_finalized: false,
            supplied_amount: 0,
            supplied_fee: 0,
            withdrawn_amount: 0,
            withdrawn_protocol_fee: 0,
            lender_asset_id,
            lending_offer_asset_id,
        }
    }

    /// SHA256 of the fields concatenated in order: a bool is one byte (0 or 1), a u64 is
    /// 8 bytes big-endian and an asset id is 32 bytes.
    #[must_use]
    pub fn storage_hash(&self) -> [u8; 32] {
        let mut bytes = Vec::with_capacity(Self::PREIMAGE_LEN);

        bytes.push(u8::from(self.is_finalized));

        for amount in [
            self.supplied_amount,
            self.supplied_fee,
            self.withdrawn_amount,
            self.withdrawn_protocol_fee,
        ] {
            bytes.extend(amount.to_be_bytes());
        }

        bytes.extend(self.lender_asset_id.to_byte_array());
        bytes.extend(self.lending_offer_asset_id.to_byte_array());

        sha256::Hash::hash(&bytes).to_byte_array()
    }

    #[must_use]
    pub fn slots(&self) -> [[u8; 32]; Self::SLOTS] {
        [self.storage_hash()]
    }

    /// The lender's share that is still in the vault: the supplied amount without the protocol fee
    /// at `protocol_fee_rate` and without what the lender has withdrawn.
    ///
    /// # Errors
    /// Returns [`LenderPrincipalVaultError::AccountingOverflow`] if the state is inconsistent.
    pub fn available_lender_shares(
        &self,
        protocol_fee_rate: u64,
    ) -> Result<u64, LenderPrincipalVaultError> {
        self.supplied_amount
            .checked_sub(self.supplied_protocol_fee(protocol_fee_rate)?)
            .and_then(|shares| shares.checked_sub(self.withdrawn_amount))
            .ok_or(LenderPrincipalVaultError::AccountingOverflow)
    }

    /// The protocol fee at `protocol_fee_rate` that is still in the vault.
    ///
    /// # Errors
    /// Returns [`LenderPrincipalVaultError::AccountingOverflow`] if the state is inconsistent.
    pub fn available_protocol_fee(
        &self,
        protocol_fee_rate: u64,
    ) -> Result<u64, LenderPrincipalVaultError> {
        self.supplied_protocol_fee(protocol_fee_rate)?
            .checked_sub(self.withdrawn_protocol_fee)
            .ok_or(LenderPrincipalVaultError::AccountingOverflow)
    }

    /// The state after supplying `amount_to_supply` with `fee_to_supply` of it being the fee.
    ///
    /// # Errors
    /// Returns [`LenderPrincipalVaultError::AccountingOverflow`] if a total exceeds u64.
    pub fn with_supply(
        &self,
        amount_to_supply: u64,
        fee_to_supply: u64,
        finalize: bool,
    ) -> Result<Self, LenderPrincipalVaultError> {
        Ok(Self {
            is_finalized: finalize,
            supplied_amount: checked_add(self.supplied_amount, amount_to_supply)?,
            supplied_fee: checked_add(self.supplied_fee, fee_to_supply)?,
            ..*self
        })
    }

    /// The state after the lender withdraws `amount_to_withdraw`.
    ///
    /// # Errors
    /// Returns [`LenderPrincipalVaultError::AccountingOverflow`] if the withdrawn total exceeds u64.
    pub fn with_lender_withdrawal(
        &self,
        amount_to_withdraw: u64,
        finalize: bool,
    ) -> Result<Self, LenderPrincipalVaultError> {
        Ok(Self {
            is_finalized: finalize,
            withdrawn_amount: checked_add(self.withdrawn_amount, amount_to_withdraw)?,
            ..*self
        })
    }

    /// The state after the protocol harvester withdraws `protocol_fee_to_withdraw`.
    ///
    /// # Errors
    /// Returns [`LenderPrincipalVaultError::AccountingOverflow`] if the withdrawn total exceeds u64.
    pub fn with_protocol_fee_withdrawal(
        &self,
        protocol_fee_to_withdraw: u64,
    ) -> Result<Self, LenderPrincipalVaultError> {
        Ok(Self {
            withdrawn_protocol_fee: checked_add(
                self.withdrawn_protocol_fee,
                protocol_fee_to_withdraw,
            )?,
            ..*self
        })
    }

    fn supplied_protocol_fee(
        &self,
        protocol_fee_rate: u64,
    ) -> Result<u64, LenderPrincipalVaultError> {
        apply_rate(self.supplied_fee, protocol_fee_rate)
            .ok_or(LenderPrincipalVaultError::AccountingOverflow)
    }

    pub(crate) fn apply(&self, program: &mut LenderPrincipalVaultProgram) {
        set_storage_slots(program, &self.slots());
    }
}

impl From<&LenderPrincipalVaultStorage> for LenderPrincipalVaultStorageTuple {
    fn from(storage: &LenderPrincipalVaultStorage) -> Self {
        (
            storage.is_finalized,
            storage.supplied_amount,
            storage.supplied_fee,
            storage.withdrawn_amount,
            storage.withdrawn_protocol_fee,
            storage.lender_asset_id.to_byte_array(),
            storage.lending_offer_asset_id.to_byte_array(),
        )
    }
}

impl From<LenderPrincipalVaultStorageTuple> for LenderPrincipalVaultStorage {
    fn from(storage: LenderPrincipalVaultStorageTuple) -> Self {
        let (
            is_finalized,
            supplied_amount,
            supplied_fee,
            withdrawn_amount,
            withdrawn_protocol_fee,
            lender_asset_id,
            lending_offer_asset_id,
        ) = storage;

        Self {
            is_finalized,
            supplied_amount,
            supplied_fee,
            withdrawn_amount,
            withdrawn_protocol_fee,
            lender_asset_id: AssetId::from_byte_array(lender_asset_id),
            lending_offer_asset_id: AssetId::from_byte_array(lending_offer_asset_id),
        }
    }
}

fn checked_add(a: u64, b: u64) -> Result<u64, LenderPrincipalVaultError> {
    a.checked_add(b)
        .ok_or(LenderPrincipalVaultError::AccountingOverflow)
}
