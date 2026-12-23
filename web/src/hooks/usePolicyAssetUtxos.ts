import { useQuery } from '@tanstack/react-query'
import { useState } from 'react'

import { OFFER_NFTS_COUNT } from '@/constants/offers'
import { isConfirmedWalletUtxo, isPolicyAssetUtxo, utxoToOutpointString } from '@/lwk/utxo'
import { useLwk } from '@/providers/lwk/useLwk'
import { useWallet } from '@/providers/wallet/useWallet'

const COINS_POLL_INTERVAL_MS = 5_000

export interface PolicyAssetUtxo {
  outpoint: string
  value: bigint
}

interface UsePolicyAssetUtxosResult {
  utxos: PolicyAssetUtxo[]
  hasUnconfirmed: boolean
  isLoading: boolean
  isRefreshingOldData: boolean
  error: Error | null
}

export function usePolicyAssetUtxos(enabled: boolean): UsePolicyAssetUtxosResult {
  const { lwkNetwork } = useLwk()
  const { getBlindedWalletUtxos, scriptPubkey } = useWallet()

  const [oldDataUpdatedAt, setOldDataUpdatedAt] = useState(0)

  const { data, dataUpdatedAt, isPending, isFetching, error } = useQuery({
    queryKey: ['wallet', 'policy-asset-utxos', scriptPubkey],
    enabled,
    staleTime: 0,
    refetchInterval: query =>
      (query.state.data?.utxos.length ?? 0) < OFFER_NFTS_COUNT && COINS_POLL_INTERVAL_MS,
    queryFn: async () => {
      const policyUtxos = (await getBlindedWalletUtxos()).filter(utxo =>
        isPolicyAssetUtxo(utxo, lwkNetwork.policyAsset()),
      )
      const confirmedUtxos = policyUtxos.filter(isConfirmedWalletUtxo)
      return {
        utxos: confirmedUtxos.map(utxo => ({
          outpoint: utxoToOutpointString(utxo),
          value: utxo.unblinded().value(),
        })),
        hasUnconfirmed: confirmedUtxos.length < policyUtxos.length,
      }
    },
  })

  if (!enabled && oldDataUpdatedAt !== dataUpdatedAt) setOldDataUpdatedAt(dataUpdatedAt)

  return {
    utxos: data?.utxos ?? [],
    hasUnconfirmed: data?.hasUnconfirmed ?? false,
    isLoading: enabled && isPending,
    isRefreshingOldData: isFetching && dataUpdatedAt === oldDataUpdatedAt,
    error,
  }
}
