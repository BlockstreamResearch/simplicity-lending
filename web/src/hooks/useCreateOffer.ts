import {
  Address,
  AssetId,
  assetIdFromIssuance,
  OutPoint,
  type Pset,
  Script,
  type TxOutSecrets,
  XOnlyPublicKey,
} from 'lwk_wasm'

import { fetchFeeRateSatPerKvbAbovePending } from '@/api/esplora/fee'
import { fetchLatestBlockHeight } from '@/api/esplora/methods'
import { NETWORK_CONFIG } from '@/constants/network-config'
import { PROTOCOL_FEE_BPS } from '@/constants/offers'
import { AssetKind, buildAssetContract, contractHashOrEmpty } from '@/lwk/assetContract'
import { buildPset } from '@/lwk/psetBuilder'
import { fetchTransaction, requireTxOut, type UpdatedPset } from '@/lwk/transaction'
import {
  assertWalletUtxoAssetAndMinimumAmount,
  requireWalletUtxo,
  WALLET_INPUT_RBF_SEQUENCE,
} from '@/lwk/utxo'
import { useLwk } from '@/providers/lwk/useLwk'
import { usePendingTransactions } from '@/providers/pendingTransactions/usePendingTransactions'
import { useWallet } from '@/providers/wallet/useWallet'
import { encodePendingOfferMetadata } from '@/simplicity/lending/metadata'
import {
  buildDerivedLendingOfferProgramParams,
  buildLendingOfferSpendInfo,
  loadLendingProgram,
} from '@/simplicity/lending/program'
import { loadScriptAuthProgram } from '@/simplicity/script-auth/program'
import { UNSPENDABLE_TAPROOT_PUBKEY } from '@/simplicity/taproot'
import { bytesToHex, hexToBytes } from '@/utils/hex'
import { getProcessingTxids } from '@/utils/pendingTransactions'
import { getPsetBlinding } from '@/utils/psetBlinding'
import { toBytes32, toUint16, toUint32, toUint64 } from '@/utils/uint'

const REISSUANCE_TOKEN_AMOUNT = 0n
const NFT_AMOUNT = 1n
const MAX_PRINCIPAL_INTEREST_RATE_BPS = 65_535

export interface CreateOfferParams {
  collateralOutpoints: string[]
  collateralAmount: bigint
  principalAssetId: string
  principalAmount: bigint
  principalInterestRate: number
  loanDurationBlocks: number
  protocolFeeKeeperAssetId: string
}

export interface CreateOfferSummary {
  inputs: Record<string, string>
  outputs: Record<string, string>
  assetIds: Record<string, string>
  scripts: Record<string, string>
  offerParameters: Record<string, string>
  metadataOpReturnHex: string
}

export function useCreateOffer() {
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

  const createOffer = async (
    params: CreateOfferParams,
  ): Promise<UpdatedPset<CreateOfferSummary>> => {
    const [receiveAddressString, wollet] = await Promise.all([getReceiveAddress(), getWollet()])
    if (!receiveAddressString) throw new Error('Missing receive address')
    await syncWallet()
    const blindedWalletUtxos = await getBlindedWalletUtxos()
    const [borrowerNftIssuanceOutpointString, lenderNftIssuanceOutpointString] =
      params.collateralOutpoints
    if (!borrowerNftIssuanceOutpointString || !lenderNftIssuanceOutpointString) {
      throw new Error('At least two collateral UTXOs are required to issue the offer NFTs')
    }
    if (new Set(params.collateralOutpoints).size !== params.collateralOutpoints.length) {
      throw new Error('Collateral UTXO list contains duplicates')
    }
    const collateralUtxos = params.collateralOutpoints.map(outpoint =>
      requireWalletUtxo(blindedWalletUtxos, outpoint, 'Collateral'),
    )
    const principalAssetString = params.principalAssetId
    const protocolFeeKeeperAssetString = params.protocolFeeKeeperAssetId
    const policyAssetString = lwkNetwork.policyAsset().toString()

    let collateralInputAmount = 0n
    for (const collateralUtxo of collateralUtxos) {
      assertWalletUtxoAssetAndMinimumAmount(collateralUtxo, policyAssetString, 1n, 'Collateral')
      collateralInputAmount += collateralUtxo.unblinded().value()
    }
    if (collateralInputAmount < params.collateralAmount) {
      throw new Error('Collateral UTXO amount is lower than required collateral amount')
    }
    if (collateralInputAmount === params.collateralAmount) {
      throw new Error('Collateral input total must exceed collateral amount to leave fees')
    }

    const collateralOutpoints = params.collateralOutpoints.map(outpoint => new OutPoint(outpoint))
    const borrowerNftIssuanceOutpoint = new OutPoint(borrowerNftIssuanceOutpointString)
    const lenderNftIssuanceOutpoint = new OutPoint(lenderNftIssuanceOutpointString)
    const [collateralTxs, currentBlockHeight, feeRate] = await Promise.all([
      Promise.all(collateralOutpoints.map(outpoint => fetchTransaction(outpoint))),
      fetchLatestBlockHeight(),
      fetchFeeRateSatPerKvbAbovePending(getProcessingTxids(pendingTxs)),
    ])
    const collateralTxOuts = collateralTxs.map((tx, index) => {
      const outpoint = collateralOutpoints[index]
      if (!outpoint) throw new Error('Missing collateral outpoint for fetched transaction')
      return requireTxOut(tx, outpoint.vout(), 'Collateral')
    })

    const receiveExplicitAddress = Address.parse(
      receiveAddressString,
      lwkNetwork,
    ).toUnconfidential()

    const borrowerNftContract = buildAssetContract(
      borrowerNftIssuanceOutpoint,
      AssetKind.BorrowerNft,
    )
    const lenderNftContract = buildAssetContract(lenderNftIssuanceOutpoint, AssetKind.LenderNft)
    const borrowerNftContractHash = await contractHashOrEmpty(borrowerNftContract)
    const lenderNftContractHash = await contractHashOrEmpty(lenderNftContract)
    const borrowerNftAsset = assetIdFromIssuance(
      borrowerNftIssuanceOutpoint,
      borrowerNftContractHash,
    )
    const lenderNftAsset = assetIdFromIssuance(lenderNftIssuanceOutpoint, lenderNftContractHash)
    const borrowerNftAssetString = borrowerNftAsset.toString()
    const lenderNftAssetString = lenderNftAsset.toString()
    const loanDurationBlocks = params.loanDurationBlocks
    if (params.principalInterestRate > MAX_PRINCIPAL_INTEREST_RATE_BPS) {
      throw new Error(
        `Interest rate is too high. Max is ${MAX_PRINCIPAL_INTEREST_RATE_BPS.toString()} bps ` +
          `(${(MAX_PRINCIPAL_INTEREST_RATE_BPS / 100).toFixed(2)}%).`,
      )
    }
    const offerParameters = {
      collateralAmount: toUint64(params.collateralAmount, 'collateralAmount'),
      principalAmount: toUint64(params.principalAmount, 'principalAmount'),
      principalInterestRate: toUint16(params.principalInterestRate, 'principalInterestRate'),
      loanExpirationTime: toUint32(currentBlockHeight + loanDurationBlocks, 'loanExpirationTime'),
      protocolFeeRate: toUint16(PROTOCOL_FEE_BPS, 'protocolFeeRate'),
    }
    const collateralAssetId = toBytes32(
      AssetId.fromString(policyAssetString).toBytes(),
      'collateralAssetId',
    )
    const principalAssetId = toBytes32(
      AssetId.fromString(principalAssetString).toBytes(),
      'principalAssetId',
    )
    const borrowerNftAssetId = toBytes32(borrowerNftAsset.toBytes(), 'borrowerNftAssetId')
    const lenderNftAssetId = toBytes32(lenderNftAsset.toBytes(), 'lenderNftAssetId')
    const protocolFeeKeeperAssetId = toBytes32(
      AssetId.fromString(protocolFeeKeeperAssetString).toBytes(),
      'protocolFeeKeeperAssetId',
    )

    const derivedLendingParams = buildDerivedLendingOfferProgramParams({
      collateralAssetId,
      principalAssetId,
      borrowerNftAssetId,
      lenderNftAssetId,
      protocolFeeKeeperAssetId,
      offerParameters,
    })
    const lendingProgram = loadLendingProgram(derivedLendingParams)
    const lendingSpendInfo = buildLendingOfferSpendInfo(lendingProgram, {
      principalAmount: offerParameters.principalAmount,
      principalInterestRate: offerParameters.principalInterestRate,
    })
    const lendingScript = lendingSpendInfo.scriptPubkey
    const lendingScriptPubkeyHex = bytesToHex(lendingScript.bytes())
    const lendingScriptHash = toBytes32(
      hexToBytes(lendingScript.jet_sha256_hex()),
      'lendingScriptHash',
    )
    const lenderNftScriptAuthProgram = loadScriptAuthProgram(lendingScriptHash)
    const lenderNftScriptAuthAddress = lenderNftScriptAuthProgram.createP2trAddress(
      XOnlyPublicKey.fromString(UNSPENDABLE_TAPROOT_PUBKEY),
      lwkNetwork,
    )
    const pendingOfferMetadataPayload = await encodePendingOfferMetadata({
      principalAssetId,
      principalAmount: offerParameters.principalAmount,
      loanExpirationTime: offerParameters.loanExpirationTime,
      principalInterestRate: offerParameters.principalInterestRate,
      protocolFeeRate: offerParameters.protocolFeeRate,
    })
    const pendingOfferMetadataScript = Script.newOpReturn(pendingOfferMetadataPayload)

    const policyAsset = lwkNetwork.policyAsset()
    const receiveExplicitScript = receiveExplicitAddress.scriptPubkey()
    const blinding = getPsetBlinding(signerType)
    const nftContractHashes = [borrowerNftContractHash, lenderNftContractHash]

    const changeAddress = await getChangeAddress()
    const { pset } = buildPset({
      network: lwkNetwork,
      inputs: collateralUtxos.map((utxo, index) => ({
        outpoint: collateralOutpoints[index],
        prevout: collateralTxOuts[index],
        asset: utxo.unblinded().asset(),
        amount: utxo.unblinded().value(),
        secrets: blinding === 'local' ? (utxo.unblinded() as TxOutSecrets) : undefined,
        walletCoin: true,
        sequence: index === 0 ? WALLET_INPUT_RBF_SEQUENCE : undefined,
        maxWeightToSatisfy: wollet.maxWeightToSatisfy(),
        issuance: nftContractHashes[index] && {
          assetAmount: NFT_AMOUNT,
          tokenAmount: REISSUANCE_TOKEN_AMOUNT,
          contractHash: nftContractHashes[index],
        },
      })),
      outputs: [
        { script: receiveExplicitScript, amount: NFT_AMOUNT, asset: borrowerNftAsset },
        {
          script: lenderNftScriptAuthAddress.scriptPubkey(),
          amount: NFT_AMOUNT,
          asset: lenderNftAsset,
        },
        { script: pendingOfferMetadataScript, amount: 0n, asset: policyAsset },
        { script: lendingScript, amount: offerParameters.collateralAmount, asset: policyAsset },
      ],
      changeAddress,
      splitChange: true,
      feeRateSatPerKvb: feeRate,
      blinding,
    })
    pset.addDetails(wollet)

    return {
      pset,
      finalize: (signedPset: Pset) => {
        const finalizedTx = wollet.finalize(signedPset).extractTx()

        return {
          finalizedTx,
          // TODO: Remove debug summary before release
          summary: {
            inputs: {
              [`Collateral ${NETWORK_CONFIG.collateralAsset.symbol}`]:
                params.collateralOutpoints.join(', '),
              borrowerNftIssuanceOutpoint: borrowerNftIssuanceOutpointString,
              lenderNftIssuanceOutpoint: lenderNftIssuanceOutpointString,
            },
            outputs: {
              '0 Borrower NFT to user': receiveExplicitAddress.toString(),
              '1 Lender NFT to ScriptAuth': lenderNftScriptAuthAddress.toString(),
              '2 Metadata OP_RETURN': bytesToHex(pendingOfferMetadataScript.bytes()),
              '3 Lending covenant': lendingScriptPubkeyHex,
            },
            assetIds: {
              collateralAssetId: policyAssetString,
              principalAssetId: principalAssetString,
              borrowerNftAssetId: borrowerNftAssetString,
              lenderNftAssetId: lenderNftAssetString,
              protocolFeeKeeperAssetId: protocolFeeKeeperAssetString,
            },
            scripts: {
              lendingScriptHash: bytesToHex(lendingScriptHash),
              lenderVaultTapleafHash: bytesToHex(derivedLendingParams.lenderVaultTapleafHash),
              protocolFeeVaultTapleafHash: bytesToHex(
                derivedLendingParams.protocolFeeVaultTapleafHash,
              ),
              principalOutputScriptHash: bytesToHex(derivedLendingParams.principalOutputScriptHash),
            },
            offerParameters: {
              collateralAmount: offerParameters.collateralAmount.toString(),
              principalAmount: offerParameters.principalAmount.toString(),
              principalInterestRate: offerParameters.principalInterestRate.toString(),
              currentBlockHeight: currentBlockHeight.toString(),
              loanDurationBlocks: loanDurationBlocks.toString(),
              loanExpirationTime: offerParameters.loanExpirationTime.toString(),
            },
            metadataOpReturnHex: bytesToHex(pendingOfferMetadataScript.bytes()),
          },
        }
      },
    }
  }

  return { createOffer }
}
