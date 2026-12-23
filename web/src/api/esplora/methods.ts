import { env } from '@/constants/env'
import { isHexString } from '@/utils/hex'

import { requestBytes, requestJson, type RequestParams, requestText } from '../client'
import { ApiError, BroadcastError } from '../errors'
import {
  type AddressInfo,
  addressInfoSchema,
  blockHeightTextSchema,
  esploraBlockSchema,
  type EsploraOutspend,
  esploraOutspendListSchema,
  type EsploraTx,
  esploraTxSchema,
  type FeeEstimates,
  feeEstimatesSchema,
  type ScriptHashTxEntry,
  scriptHashTxListSchema,
  type ScriptHashUtxoEntry,
  scriptHashUtxoListSchema,
  txIdListSchema,
  type TxStatus,
  txStatusSchema,
} from './schemas'

function buildEsploraUrl(path: string): string {
  return `${env.VITE_ESPLORA_BASE_URL}/api${path}`
}

type Resource = 'address' | 'scripthash'

function buildResourcePath(kind: Resource, identifier: string): string {
  return kind === 'address'
    ? `/address/${encodeURIComponent(identifier)}`
    : `/scripthash/${identifier}`
}

function buildTxsHistoryPath(basePath: string, lastSeenTxId?: string): string {
  return lastSeenTxId ? `${basePath}/txs/chain/${lastSeenTxId}` : `${basePath}/txs`
}

export async function fetchTx(txId: string, options: RequestParams = {}): Promise<EsploraTx> {
  return requestJson(buildEsploraUrl(`/tx/${txId}`), esploraTxSchema, { signal: options.signal })
}

export async function fetchTxStatus(txId: string, options: RequestParams = {}): Promise<TxStatus> {
  return requestJson(buildEsploraUrl(`/tx/${txId}/status`), txStatusSchema, {
    signal: options.signal,
  })
}

export async function fetchTxConfirmations(
  txId: string,
  options: RequestParams = {},
): Promise<number | null> {
  const status = await fetchTxStatus(txId, options)
  if (!status.confirmed || status.block_height === undefined) return null
  const tip = await fetchLatestBlockHeight(options)
  return tip - status.block_height + 1
}

export async function fetchTxRaw(txId: string, options: RequestParams = {}): Promise<Uint8Array> {
  return requestBytes(buildEsploraUrl(`/tx/${txId}/raw`), { signal: options.signal })
}

export async function isTxOutputSpent(txId: string, vout: number): Promise<boolean> {
  const outspends = await fetchTxOutspends(txId)
  return outspends[vout]?.spent ?? false
}

export async function fetchTxOutspends(
  txId: string,
  options: RequestParams = {},
): Promise<EsploraOutspend[]> {
  return requestJson(buildEsploraUrl(`/tx/${txId}/outspends`), esploraOutspendListSchema, {
    signal: options.signal,
  })
}

// https://github.com/ElementsProject/elements/blob/elements-23.3.1/src/validation.cpp
// https://github.com/ElementsProject/elements/blob/elements-23.3.1/src/policy/policy.cpp
const BROADCAST_ERROR_PATTERNS: [RegExp, string][] = [
  [
    /min relay fee not met|insufficient fee/i,
    'Network fee is too low. Please increase the fee and try again.',
  ],
  [
    /missingorspent/i,
    'One of the inputs has already been spent. Please refresh your balance and try again.',
  ],
  [
    /txn-mempool-conflict|txn-already-in-mempool/i,
    'Your previous transaction still needs at least 1 confirmation. Please wait before submitting another.',
  ],
  [/dust/i, 'One of the outputs is below the minimum allowed amount.'],
  [/non-final|non-bip68-final/i, 'Transaction is not yet final. Please wait and try again.'],
]

function parseBroadcastErrorMessage(body: string | undefined): string {
  const trimmedBody = body?.trim()
  if (trimmedBody) {
    for (const [pattern, message] of BROADCAST_ERROR_PATTERNS) {
      if (pattern.test(trimmedBody)) return message
    }
  }
  return trimmedBody || 'Failed to broadcast transaction.'
}

export async function broadcastTx(txHex: string, options: RequestParams = {}): Promise<string> {
  const trimmedHex = txHex.trim()
  if (!isHexString(trimmedHex)) {
    throw new ApiError('broadcastTx: txHex must be a non-empty hex string with even length')
  }
  try {
    return await requestText(buildEsploraUrl('/tx'), {
      method: 'POST',
      headers: { 'Content-Type': 'text/plain' },
      data: trimmedHex,
      signal: options.signal,
    })
  } catch (error) {
    if (error instanceof ApiError) {
      throw new BroadcastError(parseBroadcastErrorMessage(error.body), {
        status: error.status,
        body: error.body,
        cause: error,
      })
    }
    throw error
  }
}

export async function fetchLatestBlockHash(options: RequestParams = {}): Promise<string> {
  return requestText(buildEsploraUrl('/blocks/tip/hash'), { signal: options.signal })
}

export async function fetchLatestBlockHeight(options: RequestParams = {}): Promise<number> {
  return requestText(buildEsploraUrl('/blocks/tip/height'), blockHeightTextSchema, {
    params: { t: Date.now() },
    signal: options.signal,
  })
}

export async function fetchFeeEstimates(options: RequestParams = {}): Promise<FeeEstimates> {
  return requestJson(buildEsploraUrl('/fee-estimates'), feeEstimatesSchema, {
    signal: options.signal,
  })
}

export async function fetchBlockHashAtHeight(
  blockHeight: number,
  options: RequestParams = {},
): Promise<string> {
  return requestText(buildEsploraUrl(`/block-height/${blockHeight}`), { signal: options.signal })
}

export async function fetchBlockTimestampAtHeight(
  blockHeight: number,
  options: RequestParams = {},
): Promise<number> {
  const blockHash = await fetchBlockHashAtHeight(blockHeight, options)
  const block = await requestJson(buildEsploraUrl(`/block/${blockHash}`), esploraBlockSchema, {
    signal: options.signal,
  })
  return block.timestamp
}

export async function fetchBlockTxIds(
  blockHash: string,
  options: RequestParams = {},
): Promise<string[]> {
  return requestJson(buildEsploraUrl(`/block/${blockHash}/txids`), txIdListSchema, {
    signal: options.signal,
  })
}

async function fetchResourceInfo(
  kind: Resource,
  identifier: string,
  options: RequestParams,
): Promise<AddressInfo> {
  const url = buildEsploraUrl(buildResourcePath(kind, identifier))
  return requestJson(url, addressInfoSchema, { signal: options.signal })
}

async function fetchResourceUtxos(
  kind: Resource,
  identifier: string,
  options: RequestParams,
): Promise<ScriptHashUtxoEntry[]> {
  const url = buildEsploraUrl(`${buildResourcePath(kind, identifier)}/utxo`)
  return requestJson(url, scriptHashUtxoListSchema, { signal: options.signal })
}

async function fetchResourceTxs(
  kind: Resource,
  identifier: string,
  lastSeenTxId: string | undefined,
  options: RequestParams,
): Promise<ScriptHashTxEntry[]> {
  const basePath = buildResourcePath(kind, identifier)
  const url = buildEsploraUrl(buildTxsHistoryPath(basePath, lastSeenTxId))
  return requestJson(url, scriptHashTxListSchema, { signal: options.signal })
}

export async function fetchAddressInfo(
  address: string,
  options: RequestParams = {},
): Promise<AddressInfo> {
  return fetchResourceInfo('address', address, options)
}

export async function fetchAddressUtxo(
  address: string,
  options: RequestParams = {},
): Promise<ScriptHashUtxoEntry[]> {
  return fetchResourceUtxos('address', address, options)
}

export async function fetchAddressTxs(
  address: string,
  lastSeenTxId?: string,
  options: RequestParams = {},
): Promise<ScriptHashTxEntry[]> {
  return fetchResourceTxs('address', address, lastSeenTxId, options)
}

export async function fetchScriptHashInfo(
  scriptHash: string,
  options: RequestParams = {},
): Promise<AddressInfo> {
  return fetchResourceInfo('scripthash', scriptHash, options)
}

export async function fetchScriptHashUtxo(
  scriptHash: string,
  options: RequestParams = {},
): Promise<ScriptHashUtxoEntry[]> {
  return fetchResourceUtxos('scripthash', scriptHash, options)
}

export async function fetchScriptHashTxs(
  scriptHash: string,
  lastSeenTxId?: string,
  options: RequestParams = {},
): Promise<ScriptHashTxEntry[]> {
  return fetchResourceTxs('scripthash', scriptHash, lastSeenTxId, options)
}
