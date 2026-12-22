use simplex::simplicityhl::elements::{AssetId, Transaction};

/// Whether `tx` issues `asset_id` as a one-of-a-kind NFT: one unit exists and no more can ever
/// be made.
///
/// The id of a new asset is derived from the coin spent to issue it, so it can be newly issued
/// only once. More units can only be made with reissuance tokens, and there must be none.
pub fn issues_unique_nft(tx: &Transaction, asset_id: AssetId) -> bool {
    let Some(input) = tx
        .input
        .iter()
        .find(|input| input.has_issuance() && input.issuance_ids().0 == asset_id)
    else {
        return false;
    };

    let issuance = &input.asset_issuance;

    // A reissuance has the same asset id as the original issuance, so it has to be told apart.
    let is_new_asset = issuance.asset_blinding_nonce.is_null();
    let is_single_unit = issuance.amount.explicit() == Some(1);
    let has_no_reissuance_tokens =
        issuance.inflation_keys.is_null() || issuance.inflation_keys.explicit() == Some(0);

    is_new_asset && is_single_unit && has_no_reissuance_tokens
}
