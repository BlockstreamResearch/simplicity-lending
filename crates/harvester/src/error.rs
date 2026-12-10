use lending_indexer::client::IndexerClientError;

#[derive(thiserror::Error, Debug)]
pub enum HarvesterError {
    #[error("configuration error: {0}")]
    Config(#[from] config::ConfigError),

    #[error(transparent)]
    Indexer(#[from] IndexerClientError),

    #[error("invalid protocol-fee vault amount `{amount}` for offer {offer_id}")]
    InvalidAmount { offer_id: String, amount: String },

    #[error("failed to access collector state at {path}: {source}")]
    StateIo {
        path: std::path::PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("invalid collector state at {path}: {source}")]
    InvalidState {
        path: std::path::PathBuf,
        #[source]
        source: serde_json::Error,
    },

    #[error("invalid `{field}` value `{value}` in configuration")]
    InvalidSetting { field: &'static str, value: String },

    #[error("`{field}` is empty or not a valid mnemonic")]
    InvalidMnemonic { field: &'static str },

    #[error(
        "confirmed transaction {txid} has no output for the expected fee collector; collector state was left unchanged"
    )]
    CollectorScriptMismatch { txid: String },

    #[error("no active fee collector at {path}")]
    NoCollector { path: std::path::PathBuf },

    #[error("collector transaction {txid} is still in the mempool")]
    PendingInMempool { txid: String },

    #[error(
        "withdraw mnemonic key {signer_key} does not match the configured collector.withdraw_pubkey {configured}"
    )]
    WithdrawKeyMismatch {
        signer_key: String,
        configured: String,
    },

    #[error("withdraw destination address is not set")]
    MissingDestination,

    #[error("invalid destination address `{address}`")]
    InvalidAddress { address: String },

    #[error(
        "{wallet} wallet does not have enough L-BTC to pay the transaction fee; {required_fee} is required"
    )]
    InsufficientFeeFunds {
        wallet: &'static str,
        required_fee: u64,
    },

    #[error("invalid txid `{txid}`")]
    InvalidTxid { txid: String },

    #[error("invalid protocol-fee vault `{field}` `{value}` for offer {offer_id}")]
    InvalidVaultField {
        offer_id: String,
        field: &'static str,
        value: String,
    },

    #[error("saved collector outpoint {outpoint} is not an unspent fee collector UTXO")]
    MissingCollectorUtxo { outpoint: String },

    #[error("transaction {txid} has {count} fee collector outputs")]
    CollectorOutputs { txid: String, count: usize },

    #[error(transparent)]
    Signer(#[from] simplex::signer::SignerError),

    #[error(transparent)]
    Provider(#[from] simplex::provider::ProviderError),
}
