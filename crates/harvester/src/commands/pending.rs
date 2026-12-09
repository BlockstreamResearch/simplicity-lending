use std::path::Path;

use lending_contracts::programs::program::SimplexProgram;
use serde::Deserialize;
use simplex::provider::{EsploraProvider, ProviderError, ProviderTrait};
use simplex::simplicityhl::elements::{OutPoint, Transaction, Txid};

use crate::AppContext;
use crate::error::HarvesterError;
use crate::state::State;

use super::core::{esplora_provider, open_fee_collector};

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
        Some(false) => Err(HarvesterError::PendingInMempool {
            txid: txid.to_string(),
        }),
        Some(true) => confirm(ctx, path, &provider, &txid, state.pending_collector_output),
        None => {
            tracing::warn!(%txid, "collector transaction left the mempool");
            match without_pending(state) {
                Some(state) => {
                    state.save(path)?;
                    Ok(Some(state))
                }
                None => {
                    State::remove(path)?;
                    Ok(None)
                }
            }
        }
    }
}

/// The state to keep once the pending transaction is gone: the previous collector, if any.
fn without_pending(state: State) -> Option<State> {
    state.outpoint.is_some().then_some(State {
        pending_txid: None,
        pending_collector_output: false,
        ..state
    })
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
    };
    pending.save(path)?;

    esplora_provider(ctx).broadcast_transaction(transaction)?;
    tracing::info!(%txid, "broadcast collector transaction");
    Ok(())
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
            let state = State {
                outpoint: Some(outpoint),
                pending_txid: None,
                pending_collector_output: false,
            };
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
    let response = esplora_get(provider, &format!("tx/{txid}/status"))?;

    match response.status_code {
        404 => Ok(None),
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

    use simplex::simplicityhl::elements::{OutPoint, Txid};

    use crate::state::State;

    use super::without_pending;

    #[test]
    fn dropped_first_harvest_leaves_no_collector() {
        let state = State {
            outpoint: None,
            pending_txid: Some(Txid::from_str(&"aa".repeat(32)).unwrap()),
            pending_collector_output: true,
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
            };

            assert_eq!(
                without_pending(state),
                Some(State {
                    outpoint: Some(outpoint),
                    pending_txid: None,
                    pending_collector_output: false,
                })
            );
        }
    }
}
