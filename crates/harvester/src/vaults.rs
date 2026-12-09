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
    let mut offset = 0;
    let mut items = Vec::new();
    let mut total_count = 0;
    let mut total_amount = String::new();

    loop {
        let params = ProtocolFeeVaultsParams::new(ctx.settings.principal_asset.clone())
            .with_limit(MAX_LIST_LIMIT)
            .with_offset(offset);
        let page = ctx.indexer.list_protocol_fee_vaults(&params).await?;

        if offset == 0 {
            total_count = page.total_count;
            total_amount = page.total_amount;
        }

        let page_len = page.items.len() as u64;
        if page_len == 0 {
            break;
        }

        items.extend(page.items);
        offset += page_len;

        if offset >= total_count {
            break;
        }
    }

    Ok(ClaimableVaults {
        total_count,
        total_amount,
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
