import { Address, OutPoint, type Pset, SimplicityLogLevel, type TxOutSecrets } from 'lwk_wasm'

import { fetchFeeRateSatPerKvbAbovePending } from '@/api/esplora/fee'
import { NETWORK_CONFIG } from '@/constants/network-config'
import { buildPset } from '@/lwk/psetBuilder'
import {
  assertDistinctOutpoints,
  assertExplicitAmount,
  assertScriptMatches,
  fetchTransaction,
  requireExplicitAmount,
  requireExplicitAsset,
  requireTxOut,
  type UpdatedPset,
} from '@/lwk/transaction'
import {
  EXPLICIT_SIGNATURE_MAX_WEIGHT_TO_SATISFY,
  isPolicyAssetUtxo,
  requireWalletUtxo,
  WALLET_INPUT_RBF_SEQUENCE,
} from '@/lwk/utxo'
import { useLwk } from '@/providers/lwk/useLwk'
import { usePendingTransactions } from '@/providers/pendingTransactions/usePendingTransactions'
import { useWallet } from '@/providers/wallet/useWallet'
import {
  ASSET_AUTH_MAX_WEIGHT_TO_SATISFY,
  buildAssetAuthWitness,
  loadAssetAuthProgram,
} from '@/simplicity/asset-auth/program'
import { buildCovenantSpendInfo } from '@/simplicity/taproot'
import { bytesToHex } from '@/utils/hex'
import { getProcessingTxids } from '@/utils/pendingTransactions'
import { getPsetBlinding } from '@/utils/psetBlinding'
import { toBytes32, toUint32, toUint64 } from '@/utils/uint'

const NFT_AMOUNT = 1n

const BORROWER_NFT_INPUT_INDEX = 1
const BORROWER_NFT_OUTPUT_INDEX = 0

export interface ClaimPrincipalParams {
  principalOutpoint: string
  borrowerNftOutpoint: string
  feeOutpoints: string[]
  borrowerNftRecipientAddress?: string
  principalRecipientAddress?: string
}

export interface ClaimPrincipalSummary {
  inputs: Record<string, string>
  outputs: Record<string, string>
  assetIds: Record<string, string>
  amounts: Record<string, string>
  scripts: Record<string, string>
}

export function useClaimPrincipal() {
  const { lwkNetwork } = useLwk()
  const {
    getReceiveAddress,
    getChangeAddress,
    getBlindedWalletUtxos,
    getWollet,
    syncWallet,
    signerType,
  } = useWallet()
  const { pendingTxs } = usePendingTransactions()

  const claimPrincipal = async (
    params: ClaimPrincipalParams,
  ): Promise<UpdatedPset<ClaimPrincipalSummary>> => {
    const principalOutpoint = new OutPoint(params.principalOutpoint)
    const borrowerNftOutpoint = new OutPoint(params.borrowerNftOutpoint)
    const feeOutpoints = params.feeOutpoints.map(o => new OutPoint(o))
    assertDistinctOutpoints(
      [principalOutpoint, borrowerNftOutpoint, ...feeOutpoints],
      'Claim principal inputs must use distinct outpoints',
    )
    const [receiveAddressString, wollet] = await Promise.all([getReceiveAddress(), getWollet()])
    if (!receiveAddressString) throw new Error('Missing wallet receive address')
    const borrowerNftRecipient = Address.parse(
      params.borrowerNftRecipientAddress?.trim() || receiveAddressString,
      lwkNetwork,
    )
    const principalRecipient = Address.parse(
      params.principalRecipientAddress?.trim() || receiveAddressString,
      lwkNetwork,
    )
    await syncWallet()
    const blindedWalletUtxos = await getBlindedWalletUtxos()
    const feeUtxos = params.feeOutpoints.map(o =>
      requireWalletUtxo(blindedWalletUtxos, o, `Fee ${NETWORK_CONFIG.collateralAsset.symbol}`),
    )
    if (feeUtxos.some(utxo => !isPolicyAssetUtxo(utxo, lwkNetwork.policyAsset()))) {
      throw new Error(`Fee outpoints must be wallet ${NETWORK_CONFIG.collateralAsset.symbol} UTXOs`)
    }
    const [principalTx, borrowerNftTx, feeTxs, feeRate] = await Promise.all([
      fetchTransaction(principalOutpoint),
      fetchTransaction(borrowerNftOutpoint),
      Promise.all(feeOutpoints.map(o => fetchTransaction(o))),
      fetchFeeRateSatPerKvbAbovePending(getProcessingTxids(pendingTxs)),
    ])

    const principalTxOut = requireTxOut(principalTx, principalOutpoint.vout(), 'Principal')
    const borrowerNftTxOut = requireTxOut(borrowerNftTx, borrowerNftOutpoint.vout(), 'Borrower NFT')
    const feeTxOuts = feeTxs.map((tx, index) =>
      requireTxOut(tx, feeOutpoints[index].vout(), `Fee ${NETWORK_CONFIG.collateralAsset.symbol}`),
    )

    const principalAsset = requireExplicitAsset(principalTxOut, 'Principal')
    const principalAmount = requireExplicitAmount(principalTxOut, 'Principal')
    const borrowerNftAsset = requireExplicitAsset(borrowerNftTxOut, 'Borrower NFT')
    assertExplicitAmount(borrowerNftTxOut, NFT_AMOUNT, 'Borrower NFT')
    const assetAuthProgram = loadAssetAuthProgram({
      assetId: toBytes32(borrowerNftAsset.toBytes(), 'borrowerNftAssetId'),
      assetAmount: toUint64(NFT_AMOUNT, 'borrowerNftAmount'),
      withAssetBurn: false,
    })
    const assetAuthSpendInfo = buildCovenantSpendInfo(assetAuthProgram)

    assertScriptMatches(
      principalTxOut.scriptPubkey(),
      assetAuthSpendInfo.scriptPubkey,
      'Principal UTXO does not match the reconstructed borrower AssetAuth covenant',
    )
    if (feeUtxos.length === 0) throw new Error('At least one fee UTXO is required')
    const blinding = getPsetBlinding(signerType)

    const changeAddress = await getChangeAddress()
    const { pset } = buildPset({
      network: lwkNetwork,
      inputs: [
        {
          outpoint: principalOutpoint,
          prevout: principalTxOut,
          asset: principalAsset,
          amount: principalAmount,
          maxWeightToSatisfy: ASSET_AUTH_MAX_WEIGHT_TO_SATISFY,
        },
        {
          outpoint: borrowerNftOutpoint,
          prevout: borrowerNftTxOut,
          asset: borrowerNftAsset,
          amount: NFT_AMOUNT,
          maxWeightToSatisfy: EXPLICIT_SIGNATURE_MAX_WEIGHT_TO_SATISFY,
        },
        ...feeUtxos.map((utxo, index) => ({
          outpoint: feeOutpoints[index],
          prevout: feeTxOuts[index],
          asset: utxo.unblinded().asset(),
          amount: utxo.unblinded().value(),
          secrets: blinding === 'local' ? (utxo.unblinded() as TxOutSecrets) : undefined,
          walletCoin: true,
          sequence: index === 0 ? WALLET_INPUT_RBF_SEQUENCE : undefined,
          maxWeightToSatisfy: wollet.maxWeightToSatisfy(),
        })),
      ],
      outputs: [
        {
          script: borrowerNftRecipient.scriptPubkey(),
          amount: NFT_AMOUNT,
          asset: borrowerNftAsset,
        },
        {
          script: principalRecipient.scriptPubkey(),
          amount: principalAmount,
          asset: principalAsset,
          blindingPubkey: principalRecipient.blindingPubkey(),
        },
      ],
      changeAddress,
      feeRateSatPerKvb: feeRate,
      blinding,
    })
    pset.addDetails(wollet)

    return {
      pset,
      finalize: (signedPset: Pset) => {
        const txWithWalletWitnesses = wollet.finalize(signedPset).extractTx()

        const prevouts = [principalTxOut, borrowerNftTxOut, ...feeTxOuts]
        const finalizedTx = assetAuthProgram.finalizeTransaction(
          txWithWalletWitnesses,
          assetAuthSpendInfo.controlBlock(assetAuthProgram.cmr),
          prevouts,
          0,
          buildAssetAuthWitness({
            inputAssetIndex: toUint32(BORROWER_NFT_INPUT_INDEX, 'borrowerNftInputIndex'),
            outputAssetIndex: toUint32(BORROWER_NFT_OUTPUT_INDEX, 'borrowerNftOutputIndex'),
          }),
          lwkNetwork,
          SimplicityLogLevel.Trace,
        )

        return {
          finalizedTx,
          // TODO: Remove debug summary before release
          summary: {
            inputs: {
              '0 Principal AssetAuth': params.principalOutpoint,
              '1 Borrower NFT (wallet)': params.borrowerNftOutpoint,
              [`2+ Fee ${NETWORK_CONFIG.collateralAsset.symbol} (wallet)`]:
                params.feeOutpoints.join(', '),
            },
            outputs: {
              '0 Borrower NFT to recipient': borrowerNftRecipient.toString(),
              '1 Unlocked principal to recipient': principalRecipient.toString(),
              [`${NETWORK_CONFIG.collateralAsset.symbol} change`]: 'Managed by LWK',
            },
            assetIds: {
              principalAssetId: principalAsset.toString(),
              borrowerNftAssetId: borrowerNftAsset.toString(),
            },
            amounts: {
              principalAmount: principalAmount.toString(),
              borrowerNftAmount: NFT_AMOUNT.toString(),
            },
            scripts: {
              assetAuthScript: bytesToHex(assetAuthSpendInfo.scriptPubkey.bytes()),
              borrowerNftRecipientScript: bytesToHex(borrowerNftRecipient.scriptPubkey().bytes()),
            },
          },
        }
      },
    }
  }

  return { claimPrincipal }
}
