import type { Pset, TxOutSecrets } from 'lwk_wasm'

import { fetchFeeRateSatPerKvbAbovePending } from '@/api/esplora/fee'
import { NETWORK_CONFIG } from '@/constants/network-config'
import { buildPset } from '@/lwk/psetBuilder'
import { fetchTransaction, requireTxOut, type UpdatedPset } from '@/lwk/transaction'
import { requireWalletUtxo, WALLET_INPUT_RBF_SEQUENCE } from '@/lwk/utxo'
import { useLwk } from '@/providers/lwk/useLwk'
import { usePendingTransactions } from '@/providers/pendingTransactions/usePendingTransactions'
import { useWallet } from '@/providers/wallet/useWallet'
import { getProcessingTxids } from '@/utils/pendingTransactions'
import { getPsetBlinding } from '@/utils/psetBlinding'

export function useSplitCoin() {
  const { lwkNetwork } = useLwk()
  const { getChangeAddress, getBlindedWalletUtxos, getWollet, signerType } = useWallet()
  const { pendingTxs } = usePendingTransactions()

  const splitCoin = async (outpoint: string): Promise<UpdatedPset<null>> => {
    const [walletUtxos, wollet, changeAddress, feeRate] = await Promise.all([
      getBlindedWalletUtxos(),
      getWollet(),
      getChangeAddress(),
      fetchFeeRateSatPerKvbAbovePending(getProcessingTxids(pendingTxs)),
    ])
    const coin = requireWalletUtxo(walletUtxos, outpoint, NETWORK_CONFIG.collateralAsset.symbol)
    const coinOutpoint = coin.outpoint()
    const coinTx = await fetchTransaction(coinOutpoint)
    const amount = coin.unblinded().value()
    const blinding = getPsetBlinding(signerType)

    const { pset } = buildPset({
      network: lwkNetwork,
      inputs: [
        {
          outpoint: coinOutpoint,
          prevout: requireTxOut(coinTx, coinOutpoint.vout(), 'Wallet input'),
          asset: coin.unblinded().asset(),
          amount,
          secrets: blinding === 'local' ? (coin.unblinded() as TxOutSecrets) : undefined,
          walletCoin: true,
          sequence: WALLET_INPUT_RBF_SEQUENCE,
          maxWeightToSatisfy: wollet.maxWeightToSatisfy(),
        },
      ],
      outputs: [
        {
          script: changeAddress.scriptPubkey(),
          amount: amount / 2n,
          asset: lwkNetwork.policyAsset(),
          blindingPubkey: changeAddress.blindingPubkey(),
        },
      ],
      changeAddress,
      feeRateSatPerKvb: feeRate,
      blinding,
    })
    pset.addDetails(wollet)

    return {
      pset,
      finalize: (signedPset: Pset) => ({
        finalizedTx: wollet.finalize(signedPset).extractTx(),
        summary: null,
      }),
    }
  }

  return { splitCoin }
}
