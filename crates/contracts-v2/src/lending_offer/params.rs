use simplex::simplicityhl::elements::AssetId;

use crate::artifacts::contracts::asset_auth::AssetAuthProgram;
use crate::artifacts::contracts::asset_auth::derived_asset_auth::AssetAuthArguments;
use crate::artifacts::contracts::offer::lending_offer::derived_lending_offer::LendingOfferArguments;
use crate::artifacts::contracts::script_auth::ScriptAuthProgram;
use crate::artifacts::contracts::script_auth::derived_script_auth::ScriptAuthArguments;
use crate::artifacts::contracts::vault::lender_principal_vault::LenderPrincipalVaultProgram;
use crate::lender_principal_vault::LenderPrincipalVaultParameters;

/// The parameters every offer of a protocol deployment shares.
///
/// The principal asset and the protocol harvester come from `vault_parameters`, so the offer and
/// its vault always agree on them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LendingOfferParameters {
    pub vault_parameters: LenderPrincipalVaultParameters,
    pub collateral_asset_id: AssetId,
    pub tick_utxo_asset_id: AssetId,
    pub verifier_utxo_asset_id: AssetId,
    pub price_feed_id: u32,
    pub liquidation_collateral_fee_rate: u64,
}

impl LendingOfferParameters {
    #[must_use]
    pub fn principal_asset_id(&self) -> AssetId {
        self.vault_parameters.principal_asset_id
    }

    #[must_use]
    pub fn protocol_harvester_asset_id(&self) -> AssetId {
        self.vault_parameters.protocol_harvester_asset_id
    }

    /// The tapleaf hash of the ScriptAuth program that locks the offer UTXOs.
    #[must_use]
    pub fn script_auth_tapleaf_hash() -> [u8; 32] {
        ScriptAuthProgram::new(ScriptAuthArguments::default()).get_tapleaf_hash()
    }

    /// The tapleaf hash of the AssetAuth program that locks the borrower principal and the
    /// protocol collateral.
    #[must_use]
    pub fn asset_auth_tapleaf_hash() -> [u8; 32] {
        AssetAuthProgram::new(AssetAuthArguments::default()).get_tapleaf_hash()
    }

    /// The tapleaf hash of the vault program with `vault_parameters`.
    #[must_use]
    pub fn vault_tapleaf_hash(&self) -> [u8; 32] {
        LenderPrincipalVaultProgram::new(self.vault_parameters.build_arguments()).get_tapleaf_hash()
    }

    #[must_use]
    pub fn build_arguments(&self) -> LendingOfferArguments {
        LendingOfferArguments {
            collateral_asset_id: self.collateral_asset_id.to_byte_array(),
            principal_asset_id: self.principal_asset_id().to_byte_array(),
            tick_utxo_asset_id: self.tick_utxo_asset_id.to_byte_array(),
            verifier_utxo_asset_id: self.verifier_utxo_asset_id.to_byte_array(),
            price_feed_id: self.price_feed_id,
            script_auth_tapleaf_hash: Self::script_auth_tapleaf_hash(),
            asset_auth_tapleaf_hash: Self::asset_auth_tapleaf_hash(),
            lender_principal_vault_tapleaf_hash: self.vault_tapleaf_hash(),
            liquidation_collateral_fee_rate: self.liquidation_collateral_fee_rate,
            protocol_harvester_asset_id: self.protocol_harvester_asset_id().to_byte_array(),
        }
    }
}
