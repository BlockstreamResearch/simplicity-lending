import { useEffect } from 'react'

import { OFFER_NFTS_COUNT } from '@/constants/offers'
import { useFeeRateSatPerKvb } from '@/hooks/useFeeRate'
import { useNow } from '@/hooks/useNow'
import { type PolicyAssetUtxo, usePolicyAssetUtxos } from '@/hooks/usePolicyAssetUtxos'
import { estimateFeeBudgetSats } from '@/lwk/utxo'
import { usePendingTransactions } from '@/providers/pendingTransactions/usePendingTransactions'
import { useWallet } from '@/providers/wallet/useWallet'
import { isBlockingTxStuck } from '@/utils/pendingTransactions'

const STUCK_CHECK_INTERVAL_MS = 5_000

export type OfferCoinsStatus = 'loading' | 'no-funds' | 'split-required' | 'waiting' | 'ready'

interface UseOfferCoinsResult {
  utxos: PolicyAssetUtxo[]
  feeBudgetSats: bigint
  error: Error | null
  status: OfferCoinsStatus
}

/**
 * Creating an offer issues two NFTs, and a transaction input can issue only one asset, so the
 * wallet needs two L-BTC coins, even when one covers the whole collateral. A wallet funded with a
 * single transfer has one coin and splits it first, by sending it to itself as two. An offer
 * returns its change as two coins, so this usually happens once.
 *
 * - `loading`: the coins are unknown or being refreshed, so a split may not be needed.
 * - `waiting`: a split or a transfer is not confirmed yet. Another split would only waste a fee.
 * - `ready`: also after a failed request, which the form reports itself.
 */
export function useOfferCoins(isEnabled: boolean): UseOfferCoinsResult {
  const { syncWallet } = useWallet()
  const { pendingTxs, isLoading: isLoadingPendingTxs } = usePendingTransactions()
  const { utxos, hasUnconfirmed, isLoading, isRefreshingOldData, error } =
    usePolicyAssetUtxos(isEnabled)
  const feeRate = useFeeRateSatPerKvb(isEnabled)
  const now = useNow(STUCK_CHECK_INTERVAL_MS)

  const feeBudgetSats = estimateFeeBudgetSats(0, feeRate, Math.max(utxos.length, OFFER_NFTS_COUNT))
  const balance = utxos.reduce((sum, utxo) => sum + utxo.value, 0n)
  const splitTx = pendingTxs.find(
    tx =>
      tx.kind === 'split_coin' && tx.confirmationStatus !== 'failed' && !isBlockingTxStuck(tx, now),
  )

  const status = ((): OfferCoinsStatus => {
    if (isLoading || isLoadingPendingTxs) return 'loading'
    if (splitTx?.confirmationStatus === 'processing') return 'waiting'
    if (utxos.length >= OFFER_NFTS_COUNT) return balance > feeBudgetSats ? 'ready' : 'no-funds'
    if (splitTx || hasUnconfirmed) return 'waiting'
    if (error) return 'ready'
    if (balance <= feeBudgetSats) return 'no-funds'
    return isRefreshingOldData ? 'loading' : 'split-required'
  })()

  const isSplitConfirmed = splitTx !== undefined && splitTx.confirmationStatus !== 'processing'
  useEffect(() => {
    if (isEnabled && isSplitConfirmed) syncWallet().catch(console.warn)
  }, [isEnabled, isSplitConfirmed, syncWallet])

  return { utxos, feeBudgetSats, error, status }
}
