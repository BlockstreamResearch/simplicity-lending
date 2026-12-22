use simplex::provider::ProviderError;
use simplex::wallet::WalletError;

use lending_contracts::programs::lending::LendingOfferError;

use crate::indexer::IndexerClientError;

#[derive(thiserror::Error, Debug)]
pub enum SessionError {
    #[error("An offer with these parameters could never be completed")]
    InvalidOfferParameters,

    #[error("Collateral UTXOs with sufficient amount not found in wallet")]
    CollateralUtxoNotFound,

    #[error("Issuing the offer NFTs needs two policy asset UTXOs, split the one in the wallet")]
    NftIssuanceUtxoNotFound,

    #[error("Offer is not pending")]
    OfferNotPending,

    #[error("Borrower cannot accept own offer")]
    BorrowerCannotAcceptOwnOffer,

    #[error("Offer is not active")]
    OfferNotActive,

    #[error("Offer is not repaid")]
    OfferNotRepaid,

    #[error("Pending offer Utxo not found")]
    PendingOfferUtxoNotFound,

    #[error("Active offer Utxo not found")]
    ActiveOfferUtxoNotFound,

    #[error("Loan expiration time has not been reached yet")]
    LoanNotExpired,

    #[error("Lender NFT Utxo not found")]
    LenderNftUtxoNotFound,

    #[error("Borrower NFT Utxo not found in wallet")]
    BorrowerNftUtxoNotFound,

    #[error("Principal UTXOs with sufficient amount not found in wallet")]
    PrincipalUtxoNotFound,

    #[error("Borrower principal Utxo not found")]
    BorrowerPrincipalUtxoNotFound,

    #[error("Lender vault not found")]
    LenderVaultNotFound,

    #[error("Protocol fee vault not found")]
    ProtocolFeeVaultNotFound,

    #[error(
        "Repayment amount must be positive, below the current debt and leave a share for the lender"
    )]
    InvalidRepaymentAmount,

    #[error("Offer has an active lender vault")]
    ActiveLenderVaultExists,

    #[error("Offer has no active lender vault")]
    NoActiveLenderVault,

    #[error("Indexer returned invalid `{field}` value for offer: {value}")]
    InvalidOfferData { field: &'static str, value: String },

    #[error("Indexer returned an outpoint with invalid txid: {txid}")]
    InvalidIndexerOutpoint { txid: String },

    #[error("Indexer offer parameters do not match the offer creation transaction")]
    OfferParametersMismatch,

    #[error(transparent)]
    Indexer(#[from] IndexerClientError),

    #[error(transparent)]
    Signer(#[from] WalletError),

    #[error(transparent)]
    Provider(#[from] ProviderError),

    #[error(transparent)]
    Offer(#[from] LendingOfferError),
}
