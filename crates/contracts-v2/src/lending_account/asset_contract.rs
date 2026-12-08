use serde_json::{Value, json};
use simplex::simplicityhl::elements::{ContractHash, OutPoint};
use simplex::utils::tr_unspendable_key;

use crate::lending_offer::OfferType;

/// The protocol tag every contract name starts with.
const NAME_TAG: &str = "simplicity-lending/v2";

/// The protocol assets the lending account issues, each with an ELIP-0100 asset contract.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssetContractKind {
    Account,
    BorrowerNft,
    LenderNft,
    Offer,
}

impl AssetContractKind {
    /// The NFT of the offer creator: the borrower NFT of a borrower offer and the lender NFT of a
    /// lender offer.
    #[must_use]
    pub fn creator_nft(offer_type: OfferType) -> Self {
        match offer_type {
            OfferType::Borrower => Self::BorrowerNft,
            OfferType::Lender => Self::LenderNft,
        }
    }

    /// The NFT the counterparty gets on acceptance.
    #[must_use]
    pub fn counterparty_nft(offer_type: OfferType) -> Self {
        match offer_type {
            OfferType::Borrower => Self::LenderNft,
            OfferType::Lender => Self::BorrowerNft,
        }
    }

    /// The role in the contract name, after the protocol tag.
    fn name_role(self) -> &'static str {
        match self {
            Self::Account => "account",
            Self::BorrowerNft => "borrower-nft",
            Self::LenderNft => "lender-nft",
            Self::Offer => "offer",
        }
    }

    /// The ticker prefix. With 4 characters of the txid the ticker has 7 characters, which
    /// hardware wallets with 8-byte ticker buffers can show.
    fn ticker_prefix(self) -> &'static str {
        match self {
            Self::Account => "SLA",
            Self::BorrowerNft => "SLB",
            Self::LenderNft => "SLL",
            Self::Offer => "SLO",
        }
    }
}

/// The ELIP-0100 contract of the `kind` asset that the input spending `prevout` issues, with the
/// issuer `domain`.
#[must_use]
pub fn asset_contract(domain: &str, kind: AssetContractKind, prevout: &OutPoint) -> Value {
    let txid = prevout.txid.to_string();

    json!({
        "entity": { "domain": domain },
        "issuer_pubkey": issuer_pubkey(),
        "name": format!("{NAME_TAG} {} {txid}:{}", kind.name_role(), prevout.vout),
        "precision": 0,
        "ticker": format!("{}{}", kind.ticker_prefix(), &txid[..4]),
        "version": 0,
    })
}

/// The hash of the [`asset_contract`] the issuance commits to, or the all-zero hash, which commits
/// to no contract, without a `domain`.
#[must_use]
pub fn asset_contract_hash(
    domain: Option<&str>,
    kind: AssetContractKind,
    prevout: &OutPoint,
) -> ContractHash {
    domain.map_or_else(
        || ContractHash::from_byte_array([0; 32]),
        |domain| {
            ContractHash::from_json_contract(&asset_contract(domain, kind, prevout).to_string())
                .expect("the asset contract is a JSON object")
        },
    )
}

/// The `issuer_pubkey` of every asset contract: the unspendable Taproot key of Simplex, compressed
/// with the even prefix, so nobody can sign as the issuer.
fn issuer_pubkey() -> String {
    format!("02{}", tr_unspendable_key())
}
