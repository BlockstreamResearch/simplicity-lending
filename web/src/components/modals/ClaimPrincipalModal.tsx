import { useMutation } from '@tanstack/react-query'
import { useMemo } from 'react'

import { fetchFeeRateSatPerKvb } from '@/api/esplora/fee'
import { useBlockHeight } from '@/api/esplora/hooks'
import { fetchOffer } from '@/api/indexer/methods'
import type { OfferShort } from '@/api/indexer/schemas'
import { resolveNftOutpoints, toOutpoint } from '@/api/indexer/utils'
import CardAlert from '@/components/CardAlert'
import DetailsPanel from '@/components/DetailsPanel'
import HandArrowDownIcon from '@/components/icons/HandArrowDownIcon'
import AmountHeroCard from '@/components/modals/AmountHeroCard'
import OfferActionShell from '@/components/modals/OfferActionShell'
import { NETWORK_CONFIG } from '@/constants/network-config'
import { useBlockDate } from '@/hooks/useBlockDate'
import { useClaimPrincipal } from '@/hooks/useClaimPrincipal'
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
import { ASSET_AUTH_MAX_WEIGHT_TO_SATISFY } from '@/simplicity/asset-auth/program'
import { formatAmount, formatDateTime } from '@/utils/format'
import { isOfferExpired } from '@/utils/offerActions'
import { formatOfferTimeLeft } from '@/utils/offers'

const CLAIM_PRINCIPAL_WEIGHT_UNITS =
  ASSET_AUTH_MAX_WEIGHT_TO_SATISFY + EXPLICIT_SIGNATURE_MAX_WEIGHT_TO_SATISFY

interface ClaimPrincipalModalProps {
  isOpen: boolean
  offer: OfferShort
  onClose: () => void
  onSuccess: () => void
}

export default function ClaimPrincipalModal({
  isOpen,
  offer,
  onClose,
  onSuccess,
}: ClaimPrincipalModalProps) {
  const { principalAsset } = NETWORK_CONFIG
  const { syncWallet, getBlindedWalletUtxos, scriptPubkey } = useWallet()
  const { lwkNetwork } = useLwk()
  const { claimPrincipal } = useClaimPrincipal()
  const runStandardTransactionFlow = useStandardTransactionFlow()
  const { addPendingTx } = usePendingTransactions()
  const { formatPrincipalAmount, formatCollateralDisplay } = useFormatAmount()
  const { data: currentBlockHeight } = useBlockHeight()
  const dueDate = useBlockDate(offer.loan_expiration_height, offer.created_at_height)
  const isOverdue = isOfferExpired(offer, currentBlockHeight)
  const timeLeft = formatOfferTimeLeft(offer, currentBlockHeight)

  const claimBorrowerPrincipal = () =>
    runStandardTransactionFlow(async () => {
      if (!offer.borrower_principal_utxo) throw new Error('Borrower principal UTXO not found')
      const principalOutpoint = toOutpoint(offer.borrower_principal_utxo)

      const fullOffer = await fetchOffer(offer.id)
      const nftOutpoints = resolveNftOutpoints(fullOffer)
      if (!nftOutpoints) throw new Error('Offer NFT participants not found')

      await syncWallet()
      const [blindedWalletUtxos, feeRate] = await Promise.all([
        getBlindedWalletUtxos(),
        fetchFeeRateSatPerKvb(),
      ])

      const feeBudgetSats = estimateFeeBudgetSats(CLAIM_PRINCIPAL_WEIGHT_UNITS, feeRate)
      const feeUtxos = selectFeeUtxos(
        blindedWalletUtxos,
        lwkNetwork.policyAsset(),
        feeBudgetSats,
        feeRate,
      )

      return claimPrincipal({
        principalOutpoint,
        borrowerNftOutpoint: nftOutpoints.borrowerNft,
        feeOutpoints: feeUtxos.map(utxoToOutpointString),
      })
    })

  const { mutate, reset, data, status } = useMutation({
    mutationFn: claimBorrowerPrincipal,
    onSuccess: result => {
      void addPendingTx({
        txid: result.txid,
        kind: 'claim_principal',
        walletScriptPubkey: scriptPubkey ?? '',
        offerId: offer.id,
        previousOfferStatus: offer.status,
        expectedOfferStatus: offer.status,
      })
    },
  })

  const txSummary = useMemo(
    () => [
      {
        label: 'Principal',
        value: formatPrincipalAmount(offer.principal_amount),
      },
    ],
    [offer, formatPrincipalAmount],
  )

  return (
    <OfferActionShell
      isOpen={isOpen}
      title='Claim Principal'
      icon={{ Icon: HandArrowDownIcon, tone: 'accent' }}
      action={{
        label: `Claim ${formatPrincipalAmount(offer.principal_amount)}`,
        variant: 'primary',
        eyebrow: 'Claim Principal',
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
          label='Claim'
          tooltip='The loan amount the lender supplied. It goes to your wallet.'
          icon={principalAsset.icon}
          value={formatAmount(offer.principal_amount, principalAsset.decimals)}
          unit={principalAsset.symbol}
        />
        {offer.status === 'active' && isOverdue && (
          <CardAlert
            variant='danger'
            isFilled
            description={`The lender can now liquidate your collateral. Claim and repay ${formatPrincipalAmount(offer.current_debt)} to keep it.`}
          />
        )}
        {offer.status === 'active' ? (
          <DetailsPanel
            title='Loan Details'
            rows={[
              {
                label: 'To Repay',
                value: formatPrincipalAmount(offer.current_debt),
                tooltip: 'What you still owe, interest included. You can repay it in parts.',
              },
              {
                label: isOverdue ? 'Deadline Was' : 'Repay By',
                value: (
                  <span className={isOverdue ? 'text-danger' : undefined}>
                    {dueDate ? formatDateTime(dueDate) : '–'}
                    {timeLeft && <span className='text-muted'> ({timeLeft} left)</span>}
                  </span>
                ),
                tooltip: isOverdue
                  ? undefined
                  : 'Repay before this date, or the lender can take your collateral.',
              },
              {
                label: 'Collateral Locked',
                value: formatCollateralDisplay(offer.collateral_remaining),
                tooltip: 'Each repayment returns a share of it to your wallet.',
              },
            ]}
          />
        ) : (
          <section className='bg-surface-secondary text-muted flex flex-col gap-1.5 rounded-xl p-6'>
            <h4 className='text-h4'>The lender took your collateral</h4>
            <p className='text-base'>The loan amount is still yours. Claim it to your wallet.</p>
          </section>
        )}
      </div>
    </OfferActionShell>
  )
}
