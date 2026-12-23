import { useCallback } from 'react'

import { broadcastTx } from '@/api/esplora/methods'
import { getStandardTransactionSteps } from '@/components/TransactionStepper/transactionSteps'
import type { UpdatedPset } from '@/lwk/transaction'
import { useTxProgress } from '@/providers/txProgress/useTxProgress'
import { useWallet } from '@/providers/wallet/useWallet'

export interface TransactionFlowResult<TSummary> {
  txid: string
  summary: TSummary
}

type RunStandardTransactionFlow = <TSummary>(
  build: () => Promise<UpdatedPset<TSummary>>,
) => Promise<TransactionFlowResult<TSummary>>

export function useStandardTransactionFlow(): RunStandardTransactionFlow {
  const { signPset, signerType, applyBroadcastTransaction, holdAccount } = useWallet()
  const { startTxProgress, setTxProgressError } = useTxProgress()

  return useCallback<RunStandardTransactionFlow>(
    async build => {
      const releaseAccount = holdAccount()
      try {
        const advance = startTxProgress(getStandardTransactionSteps(signerType))
        const { pset, finalize } = await build()

        await advance('signing')
        const signedPset = await signPset(pset)

        await advance('finalizing')
        const { finalizedTx, summary } = finalize(signedPset)

        await advance('broadcasting')
        const txid = await broadcastTx(finalizedTx.toString())

        applyBroadcastTransaction(finalizedTx)

        return { txid, summary }
      } catch (error) {
        setTxProgressError(error)
        throw error
      } finally {
        releaseAccount()
      }
    },
    [
      setTxProgressError,
      signPset,
      signerType,
      applyBroadcastTransaction,
      startTxProgress,
      holdAccount,
    ],
  )
}
