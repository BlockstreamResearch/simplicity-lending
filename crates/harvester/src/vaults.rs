use lending_indexer::api::{MAX_LIST_LIMIT, ProtocolFeeVaultDto};
use lending_indexer::client::ProtocolFeeVaultsParams;

use crate::AppContext;
use crate::error::HarvesterError;

pub struct ClaimableVaults {
    pub total_count: u64,
    pub total_amount: String,
    pub items: Vec<ProtocolFeeVaultDto>,
}

pub async fn fetch_claimable_vaults(ctx: &AppContext) -> Result<ClaimableVaults, HarvesterError> {
    let mut params = ProtocolFeeVaultsParams::new(ctx.settings.principal_asset.clone())
        .with_limit(MAX_LIST_LIMIT);
    let first_page = ctx.indexer.list_protocol_fee_vaults(&params).await?;
    let mut items = first_page.items;
    let mut next_cursor = first_page.next_cursor;

    while let Some(cursor) = next_cursor {
        params = params.with_after(cursor);
        let page = ctx.indexer.list_protocol_fee_vaults(&params).await?;
        items.extend(page.items);
        next_cursor = page.next_cursor;
    }

    Ok(ClaimableVaults {
        total_count: first_page.total_count,
        total_amount: first_page.total_amount,
        items,
    })
}

/// Pairs each vault with its parsed amount, skipping vaults whose amount is not a valid `u64`.
pub fn with_amounts(items: Vec<ProtocolFeeVaultDto>) -> (Vec<ProtocolFeeVaultDto>, Vec<u64>) {
    items
        .into_iter()
        .filter_map(|vault| match parse_amount(&vault) {
            Ok(amount) => Some((vault, amount)),
            Err(err) => {
                tracing::warn!(offer_id = %vault.offer_id, error = %err, "skipping vault");
                None
            }
        })
        .unzip()
}

fn parse_amount(vault: &ProtocolFeeVaultDto) -> Result<u64, HarvesterError> {
    vault
        .amount
        .parse()
        .map_err(|_| HarvesterError::InvalidAmount {
            offer_id: vault.offer_id.clone(),
            amount: vault.amount.clone(),
        })
}

#[cfg(test)]
mod tests {
    use lending_indexer::api::ProtocolFeeVaultDto;

    fn vault(offer_id: &str, amount: &str) -> ProtocolFeeVaultDto {
        ProtocolFeeVaultDto {
            offer_id: offer_id.to_owned(),
            txid: "aa".repeat(32),
            vout: 0,
            amount: amount.to_owned(),
            supply_goal: amount.to_owned(),
            borrower_nft_asset: "bb".repeat(32),
            protocol_fee_keeper_asset: "cc".repeat(32),
            created_at_height: 1,
            updated_at_height: 1,
        }
    }

    #[test]
    fn a_bad_amount_skips_only_that_vault() {
        let (vaults, amounts) = super::with_amounts(vec![
            vault("1", "500"),
            vault("2", "-1"),
            vault("3", "nope"),
            vault("4", "200"),
        ]);

        let offer_ids: Vec<_> = vaults.iter().map(|vault| vault.offer_id.as_str()).collect();
        assert_eq!(offer_ids, ["1", "4"]);
        assert_eq!(amounts, [500, 200]);
    }
}
