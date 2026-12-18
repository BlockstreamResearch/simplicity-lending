import { useMutation } from '@tanstack/react-query'
import { useMemo } from 'react'

import { fetchFeeRateSatPerKvb } from '@/api/esplora/fee'
import { useBlockHeight } from '@/api/esplora/hooks'
import { fetchOffer } from '@/api/indexer/methods'
import type { OfferShort } from '@/api/indexer/schemas'
import { resolveNftOutpoints, resolvePendingOutpoint } from '@/api/indexer/utils'
import { useAssetPriceUsd } from '@/api/prices/hooks'
import DetailsPanel from '@/components/DetailsPanel'
import TrashBinIcon from '@/components/icons/TrashBinIcon'
import AmountHeroCard from '@/components/modals/AmountHeroCard'
import OfferActionShell from '@/components/modals/OfferActionShell'
import { NETWORK_CONFIG } from '@/constants/network-config'
import { useBlockDate } from '@/hooks/useBlockDate'
import { useCancelOffer } from '@/hooks/useCancelOffer'
import { useFormatAmount } from '@/hooks/useFormatAmount'
import { useStandardTransactionFlow } from '@/hooks/useStandardTransactionFlow'
import {
  estimateFeeBudgetSats,
  EXPLICIT_SIGNATURE_MAX_WEIGHT_TO_SATISFY,
  selectFeeUtxos,
  utxoToOutpointString,
} from '@/lwk/utxo'
import { useLwk } from '@/providers/lwk/useLwk'
import { usePendingTransactions } from '@/providers/pendingTransactions/usePendingTransactions'
import { useWallet } from '@/providers/wallet/useWallet'
import { LENDING_MAX_WEIGHT_TO_SATISFY } from '@/simplicity/lending/program'
import { SCRIPT_AUTH_MAX_WEIGHT_TO_SATISFY } from '@/simplicity/script-auth/program'
import { formatDateTime, formatUsd } from '@/utils/format'
import { isOfferExpired } from '@/utils/offerActions'
import { calcInterest } from '@/utils/offers'

const CANCEL_WEIGHT_UNITS =
  LENDING_MAX_WEIGHT_TO_SATISFY.OfferCancellation +
  SCRIPT_AUTH_MAX_WEIGHT_TO_SATISFY +
  EXPLICIT_SIGNATURE_MAX_WEIGHT_TO_SATISFY

interface CancelOfferModalProps {
  isOpen: boolean
  offer: OfferShort
  onClose: () => void
  onSuccess: () => void
}

export default function CancelOfferModal({
  isOpen,
  offer,
  onClose,
  onSuccess,
}: CancelOfferModalProps) {
  const { syncWallet, getBlindedWalletUtxos, getReceiveAddress, scriptPubkey } = useWallet()
  const { lwkNetwork } = useLwk()
  const { cancelOffer } = useCancelOffer()
  const runStandardTransactionFlow = useStandardTransactionFlow()
  const { addPendingTx } = usePendingTransactions()
  const { formatCollateralDisplay, formatCollateralAmount, formatPrincipalAmount, collateralUnit } =
    useFormatAmount()
  const createdDate = useBlockDate(offer.created_at_height)
  const { data: currentBlockHeight } = useBlockHeight()
  const collateralPriceUsd = useAssetPriceUsd(NETWORK_CONFIG.collateralAsset.id)
  const collateralUsd = formatUsd(
    offer.collateral_amount,
    NETWORK_CONFIG.collateralAsset.decimals,
    collateralPriceUsd,
  )

  const cancelBorrowOffer = () =>
    runStandardTransactionFlow(async () => {
      const fullOffer = await fetchOffer(offer.id)
      const pendingOfferOutpoint = resolvePendingOutpoint(fullOffer)
      if (!pendingOfferOutpoint) throw new Error('Pending offer UTXO not found')

      const nftOutpoints = resolveNftOutpoints(fullOffer)
      if (!nftOutpoints) throw new Error('Offer NFT participants not found')

      const collateralRecipientAddress = await getReceiveAddress()
      if (!collateralRecipientAddress) throw new Error('Missing wallet receive address')

      await syncWallet()
      const [blindedWalletUtxos, feeRate] = await Promise.all([
        getBlindedWalletUtxos(),
        fetchFeeRateSatPerKvb(),
      ])

      const feeBudgetSats = estimateFeeBudgetSats(CANCEL_WEIGHT_UNITS, feeRate)
      const feeUtxos = selectFeeUtxos(
        blindedWalletUtxos,
        lwkNetwork.policyAsset(),
        feeBudgetSats,
        feeRate,
      )

      return cancelOffer({
        pendingOfferOutpoint,
        lenderNftOutpoint: nftOutpoints.lenderNft,
        borrowerNftOutpoint: nftOutpoints.borrowerNft,
        collateralRecipientAddress,
        feeOutpoints: feeUtxos.map(utxoToOutpointString),
      })
    })

  const { mutate, reset, data, status } = useMutation({
    mutationFn: cancelBorrowOffer,
    onSuccess: result => {
      void addPendingTx({
        txid: result.txid,
        kind: 'cancel_offer',
        walletScriptPubkey: scriptPubkey ?? '',
        offerId: offer.id,
        previousOfferStatus: 'pending',
        expectedOfferStatus: 'cancelled',
      })
    },
  })

  const txSummary = useMemo(
    () => [
      { label: 'Collateral Returned', value: formatCollateralDisplay(offer.collateral_amount) },
    ],
    [offer, formatCollateralDisplay],
  )

  return (
    <OfferActionShell
      isOpen={isOpen}
      title='Cancel Offer'
      icon={{ Icon: TrashBinIcon, tone: 'danger' }}
      action={{
        label: 'Cancel Offer',
        variant: 'danger-soft',
        eyebrow: 'Cancel Offer',
        summary: txSummary,
        status,
        txid: data?.txid,
        onConfirm: () => mutate(),
      }}
      onClose={() => {
        reset()
        onClose()
      }}
      onSuccess={onSuccess}
    >
      <div className='text-foreground flex flex-col gap-8'>
        <AmountHeroCard
          label='Collateral Locked'
          tooltip='The collateral you locked when creating the offer.'
          icon={NETWORK_CONFIG.collateralAsset.icon}
          value={formatCollateralAmount(offer.collateral_amount)}
          unit={collateralUnit}
          caption={collateralUsd && `≈ ${collateralUsd} at today's price`}
        />
        <DetailsPanel
          title='Offer Details'
          rows={[
            { label: 'Asked For', value: formatPrincipalAmount(offer.principal_amount) },
            {
              label: 'Interest Offered',
              value: formatPrincipalAmount(
                calcInterest(offer.principal_amount, offer.interest_rate),
              ),
            },
            { label: 'Created', value: createdDate ? formatDateTime(createdDate) : '–' },
          ]}
        />
        <section className='bg-surface-secondary text-muted flex flex-col gap-1.5 rounded-xl p-6'>
          <h4 className='text-h4'>Your collateral comes back to your wallet</h4>
          <p className='text-base'>
            {isOfferExpired(offer, currentBlockHeight)
              ? 'Nobody accepted it before the deadline, so nobody can accept it now.'
              : 'Nobody can accept the offer after you cancel it.'}
          </p>
        </section>
      </div>
    </OfferActionShell>
  )
}
