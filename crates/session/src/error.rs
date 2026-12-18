use simplex::provider::ProviderError;
use simplex::wallet::WalletError;

use lending_contracts::programs::issuance_factory::IssuanceFactoryError;
use lending_contracts::programs::lending::LendingOfferError;

use crate::indexer::IndexerClientError;

#[derive(thiserror::Error, Debug)]
pub enum SessionError {
    #[error("Invalid session state for this operation")]
    InvalidState,

    #[error("Borrower account already exists")]
    BorrowerAccountAlreadyExists,

    #[error("No policy UTXOs available")]
    NoPolicyUtxos,

    #[error("Factory not found")]
    FactoryNotFound,

    #[error("Factory program Utxo not found")]
    FactoryProgramUtxoNotFound,

    #[error("Auth NFT Utxo not found in wallet")]
    AuthNftUtxoNotFound,

    #[error("Collateral UTXOs with sufficient amount not found in wallet")]
    CollateralUtxoNotFound,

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
    Factory(#[from] IssuanceFactoryError),

    #[error(transparent)]
    Offer(#[from] LendingOfferError),
}
