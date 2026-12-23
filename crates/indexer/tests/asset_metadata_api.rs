//! Integration tests for the `.well-known` asset domain proof endpoint.

mod common;

use reqwest::StatusCode;
use sqlx::PgPool;

use crate::common::api::start_api;
use crate::common::{offer_model, seed_offer_row};

#[sqlx::test]
async fn serves_domain_proof_only_for_indexed_protocol_assets(pool: PgPool) -> anyhow::Result<()> {
    let mut offer = offer_model(0xA55E7, 101);
    offer.borrower_nft_asset_id = vec![0xac; 32];
    offer.lender_nft_asset_id = vec![0xad; 32];
    seed_offer_row(&pool, &mut offer).await?;

    let (base_url, server) = start_api(pool).await?;

    let http = reqwest::Client::new();
    // Both offer NFTs are provable.
    for asset_id in ["ac".repeat(32), "ad".repeat(32)] {
        let proof = http
            .get(format!(
                "{base_url}/.well-known/liquid-asset-proof-{asset_id}"
            ))
            .send()
            .await?;
        assert_eq!(proof.status(), StatusCode::OK, "{asset_id}");
        // The proof names the request host (what the registry connects to).
        assert_eq!(
            proof.text().await?,
            format!("Authorize linking the domain name 127.0.0.1 to the Liquid asset {asset_id}")
        );
    }

    for missing in [
        format!("liquid-asset-proof-{}", "00".repeat(32)), // unknown asset
        "liquid-asset-proof-nothex".to_string(),           // malformed asset id
        "security.txt".to_string(),                        // unrelated well-known file
    ] {
        let response = http
            .get(format!("{base_url}/.well-known/{missing}"))
            .send()
            .await?;
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{missing}");
    }

    server.stop().await;
    Ok(())
}
