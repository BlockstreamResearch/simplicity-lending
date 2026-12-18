use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use lending_contracts::programs::program::SimplexProgram;
use serde::Deserialize;
use simplex::elements::EsploraProvider;
use simplex::provider::{ProviderError, ProviderTrait};
use simplex::simplicityhl::elements::{OutPoint, Transaction, Txid};

use crate::AppContext;
use crate::error::HarvesterError;
use crate::state::State;

use super::core::{esplora_provider, open_fee_collector};

/// How long a broadcast transaction may stay unknown to Esplora before it counts as dropped.
const VANISH_GRACE_SECS: u64 = 600;

pub(super) fn settle_pending(
    ctx: &AppContext,
    path: &Path,
    state: Option<State>,
) -> Result<Option<State>, HarvesterError> {
    let Some(state) = state else {
        return Ok(None);
    };
    let Some(txid) = state.pending_txid else {
        return Ok(state.outpoint.is_some().then_some(state));
    };
    let provider = esplora_provider(ctx);

    match transaction_status(&provider, &txid)? {
        Some(true) => confirm(ctx, path, &provider, &txid, state.pending_collector_output),
        None if !broadcast_recently(state.pending_since, now_secs()) => {
            tracing::warn!(%txid, "collector transaction left the mempool");
            let state = without_pending(state);
            State::store(path, state.as_ref())?;

            Ok(state)
        }
        // In the mempool, or broadcast too recently for Esplora to know it yet.
        Some(false) | None => Err(HarvesterError::PendingInMempool {
            txid: txid.to_string(),
        }),
    }
}

/// The state to keep once the pending transaction is gone: the previous collector, if any.
fn without_pending(state: State) -> Option<State> {
    state.outpoint.map(State::settled)
}

/// Esplora may not see a just-broadcast transaction yet, so it is not treated as dropped at once.
fn broadcast_recently(pending_since: Option<u64>, now: u64) -> bool {
    pending_since.is_some_and(|since| now.saturating_sub(since) < VANISH_GRACE_SECS)
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

pub(super) fn publish(
    ctx: &AppContext,
    path: &Path,
    previous: Option<&State>,
    transaction: &Transaction,
    keeps_collector: bool,
) -> Result<(), HarvesterError> {
    let txid = transaction.txid();
    let pending = State {
        outpoint: previous.and_then(|state| state.outpoint),
        pending_txid: Some(txid),
        pending_collector_output: keeps_collector,
        pending_since: Some(now_secs()),
    };
    pending.save(path)?;

    match esplora_provider(ctx).broadcast_transaction(transaction) {
        Ok(_) => tracing::info!(%txid, "broadcast collector transaction"),
        Err(err) if already_known(&err) => {
            tracing::info!(%txid, "the node already has the collector transaction");
        }
        Err(err) => {
            if refused(&err) {
                State::store(path, previous)?;
            }
            return Err(err.into());
        }
    }
    Ok(())
}

/// The node rejected the transaction because it already has it, in the mempool or in a block,
/// so the pending state stays.
fn already_known(err: &ProviderError) -> bool {
    const KNOWN: [&str; 4] = [
        "txn-already-in-mempool",
        "txn-already-known",
        "already in block chain",
        "outputs already in utxo set",
    ];

    matches!(
        err,
        ProviderError::BroadcastRejected { message, .. }
            if KNOWN.iter().any(|known| message.to_lowercase().contains(known))
    )
}

/// The node turned the transaction down, so it cannot be in the mempool; a timeout, a rate limit
/// or a server error leaves that open. Check [`already_known`] first.
fn refused(err: &ProviderError) -> bool {
    matches!(
        err,
        ProviderError::BroadcastRejected { status, .. } if (400..500).contains(status) && *status != 429
    )
}

fn confirm(
    ctx: &AppContext,
    path: &Path,
    provider: &EsploraProvider,
    txid: &Txid,
    expects_collector: bool,
) -> Result<Option<State>, HarvesterError> {
    let script = open_fee_collector(ctx)?.get_script_pubkey();
    let transaction = provider.fetch_transaction(txid)?;
    let outputs: Vec<_> = transaction
        .output
        .iter()
        .enumerate()
        .filter(|(_, output)| output.script_pubkey == script)
        .map(|(index, _)| index as u32)
        .collect();

    match outputs.as_slice() {
        [vout] => {
            let outpoint = OutPoint {
                txid: *txid,
                vout: *vout,
            };
            let state = State::settled(outpoint);
            state.save(path)?;
            tracing::info!(%outpoint, "collector transaction confirmed");
            Ok(Some(state))
        }
        [] if !expects_collector => {
            State::remove(path)?;
            tracing::info!(%txid, "withdrawal transaction confirmed");
            Ok(None)
        }
        [] => Err(HarvesterError::CollectorScriptMismatch {
            txid: txid.to_string(),
        }),
        _ => Err(HarvesterError::CollectorOutputs {
            txid: txid.to_string(),
            count: outputs.len(),
        }),
    }
}

fn transaction_status(
    provider: &EsploraProvider,
    txid: &Txid,
) -> Result<Option<bool>, HarvesterError> {
    // Esplora answers `{"confirmed": false}` for unknown txids, so only `tx/{txid}` can tell a vanished one.
    let response = esplora_get(provider, &format!("tx/{txid}/status"))?;

    match response.status_code {
        200 => {
            let confirmed = response
                .json::<TxStatus>()
                .map_err(|err| ProviderError::Deserialize(err.to_string()))?
                .confirmed;
            if confirmed {
                return Ok(Some(true));
            }
            let response = esplora_get(provider, &format!("tx/{txid}"))?;
            match response.status_code {
                404 => Ok(None),
                200 => Ok(Some(false)),
                status => Err(http_error(status, &response.reason_phrase)),
            }
        }
        status => Err(http_error(status, &response.reason_phrase)),
    }
}

fn esplora_get(provider: &EsploraProvider, path: &str) -> Result<minreq::Response, HarvesterError> {
    minreq::get(format!("{}/{path}", provider.esplora_url))
        .with_timeout(provider.timeout.as_secs())
        .send()
        .map_err(|err| ProviderError::Request(err.to_string()).into())
}

fn http_error(status: u16, reason: &str) -> HarvesterError {
    ProviderError::Request(format!("HTTP {status}: {reason}")).into()
}

#[derive(Deserialize)]
struct TxStatus {
    confirmed: bool,
}

#[cfg(test)]
mod tests {
    use std::str::FromStr;

    use simplex::provider::ProviderError;
    use simplex::simplicityhl::elements::{OutPoint, Txid};

    use crate::state::State;

    use super::{VANISH_GRACE_SECS, already_known, broadcast_recently, refused, without_pending};

    #[test]
    fn dropped_first_harvest_leaves_no_collector() {
        let state = State {
            outpoint: None,
            pending_txid: Some(Txid::from_str(&"aa".repeat(32)).unwrap()),
            pending_collector_output: true,
            pending_since: Some(1_700_000_000),
        };

        assert_eq!(without_pending(state), None);
    }

    #[test]
    fn dropped_deposit_or_withdrawal_keeps_the_previous_collector() {
        let outpoint = OutPoint {
            txid: Txid::from_str(&"aa".repeat(32)).unwrap(),
            vout: 1,
        };

        for keeps_collector in [true, false] {
            let state = State {
                outpoint: Some(outpoint),
                pending_txid: Some(Txid::from_str(&"bb".repeat(32)).unwrap()),
                pending_collector_output: keeps_collector,
                pending_since: Some(1_700_000_000),
            };

            assert_eq!(
                without_pending(state),
                Some(State {
                    outpoint: Some(outpoint),
                    pending_txid: None,
                    pending_collector_output: false,
                    pending_since: None,
                })
            );
        }
    }

    #[test]
    fn an_unknown_transaction_counts_as_dropped_only_after_the_grace_period() {
        let since = 1_700_000_000;

        assert!(broadcast_recently(Some(since), since));
        assert!(broadcast_recently(
            Some(since),
            since + VANISH_GRACE_SECS - 1
        ));
        assert!(!broadcast_recently(Some(since), since + VANISH_GRACE_SECS));
        assert!(broadcast_recently(Some(since), since - 5));
        assert!(!broadcast_recently(None, since));
    }

    #[test]
    fn only_a_client_error_means_the_broadcast_was_refused() {
        let rejected = |status| ProviderError::BroadcastRejected {
            status,
            url: "http://esplora/tx".to_owned(),
            message: "bad-txns-inputs-missingorspent".to_owned(),
        };

        assert!(refused(&rejected(400)));
        assert!(!refused(&rejected(429)));
        assert!(!refused(&rejected(502)));
        assert!(!refused(&ProviderError::Request("timed out".to_owned())));
    }

    #[test]
    fn a_transaction_the_node_already_has_is_not_a_failed_broadcast() {
        let rejected = |message: &str| ProviderError::BroadcastRejected {
            status: 400,
            url: "http://esplora/tx".to_owned(),
            message: message.to_owned(),
        };

        for message in [
            r#"sendrawtransaction RPC error: {"code":-26,"message":"txn-already-in-mempool"}"#,
            r#"sendrawtransaction RPC error: {"code":-26,"message":"txn-already-known"}"#,
            r#"sendrawtransaction RPC error: {"code":-27,"message":"Transaction already in block chain"}"#,
            r#"sendrawtransaction RPC error: {"code":-27,"message":"Transaction outputs already in utxo set"}"#,
        ] {
            assert!(already_known(&rejected(message)), "{message}");
        }
        assert!(!already_known(&rejected("bad-txns-inputs-missingorspent")));
        assert!(!already_known(&rejected("txn-mempool-conflict")));
        assert!(!already_known(&ProviderError::Request(
            "txn-already-in-mempool".to_owned()
        )));
    }
}
