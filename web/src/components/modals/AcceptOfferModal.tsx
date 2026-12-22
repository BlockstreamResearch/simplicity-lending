import { useMutation, useQuery } from '@tanstack/react-query'
import { useMemo } from 'react'

import { FALLBACK_FEE_RATE_SAT_PER_KVB, fetchFeeRateSatPerKvb } from '@/api/esplora/fee'
import { useBlockHeight } from '@/api/esplora/hooks'
import { esploraQueryKeys } from '@/api/esplora/queryKeys'
import { fetchOffer } from '@/api/indexer/methods'
import type { OfferShort } from '@/api/indexer/schemas'
import { resolveNftOutpoints, resolvePendingOutpoint } from '@/api/indexer/utils'
import { useAssetPriceUsd } from '@/api/prices/hooks'
import CardAlert from '@/components/CardAlert'
import DetailsPanel from '@/components/DetailsPanel'
import PlusBoldIcon from '@/components/icons/PlusBoldIcon'
import LoanRiskChip from '@/components/LoanRiskChip'
import OfferActionShell from '@/components/modals/OfferActionShell'
import { NETWORK_CONFIG } from '@/constants/network-config'
import { useAcceptOffer } from '@/hooks/useAcceptOffer'
import { useBlockDate } from '@/hooks/useBlockDate'
import { useFormatAmount } from '@/hooks/useFormatAmount'
import { useStandardTransactionFlow } from '@/hooks/useStandardTransactionFlow'
import {
  estimateFeeBudgetSats,
  selectAssetUtxos,
  selectFeeUtxos,
  utxoToOutpointString,
} from '@/lwk/utxo'
import { useLwk } from '@/providers/lwk/useLwk'
import { usePendingTransactions } from '@/providers/pendingTransactions/usePendingTransactions'
import { useWallet } from '@/providers/wallet/useWallet'
import { LENDING_MAX_WEIGHT_TO_SATISFY } from '@/simplicity/lending/program'
import { SCRIPT_AUTH_MAX_WEIGHT_TO_SATISFY } from '@/simplicity/script-auth/program'
import {
  DISPLAY_LOCALE,
  formatAmount,
  formatDateTime,
  formatShortDate,
  formatUsd,
  truncateAddress,
} from '@/utils/format'
import { isOfferExpired } from '@/utils/offerActions'
import {
  computeAprAfterFees,
  formatLtvPercent,
  formatOfferTimeLeft,
  formatProtocolFeeRate,
  getLenderNetInterest,
  getLenderPayout,
  getOfferLtv,
} from '@/utils/offers'

const ACCEPT_WEIGHT_UNITS =
  LENDING_MAX_WEIGHT_TO_SATISFY.OfferAcceptance + SCRIPT_AUTH_MAX_WEIGHT_TO_SATISFY

interface AcceptOfferModalProps {
  isOpen: boolean
  offer: OfferShort
  onClose: () => void
  onSuccess: () => void
}

export default function AcceptOfferModal({
  isOpen,
  offer,
  onClose,
  onSuccess,
}: AcceptOfferModalProps) {
  const { principalAsset, collateralAsset } = NETWORK_CONFIG
  const { syncWallet, getBlindedWalletUtxos, scriptPubkey, confirmedBalances } = useWallet()
  const { lwkNetwork } = useLwk()
  const { acceptOffer } = useAcceptOffer()
  const runStandardTransactionFlow = useStandardTransactionFlow()
  const { addPendingTx } = usePendingTransactions()
  const { formatCollateralDisplay, formatPrincipalAmount } = useFormatAmount()
  const collateralPriceUsd = useAssetPriceUsd(collateralAsset.id)
  const { data: currentBlockHeight } = useBlockHeight()
  const dueDate = useBlockDate(offer.loan_expiration_height, offer.created_at_height)
  const lenderNetInterest = getLenderNetInterest(offer)
  const apr = computeAprAfterFees(
    offer.interest_rate,
    offer.loan_expiration_height - offer.created_at_height,
    offer.protocol_fee_rate,
  )
  const ltv = getOfferLtv(offer, collateralPriceUsd)
  const dueShortDate = dueDate && formatShortDate(dueDate)
  const timeLeft = formatOfferTimeLeft(offer, currentBlockHeight)
  const unavailableReason = (() => {
    if (offer.status === 'cancelled') return 'The borrower has cancelled this offer.'
    if (offer.status !== 'pending') return 'This offer has already been accepted.'
    if (isOfferExpired(offer, currentBlockHeight)) {
      return 'This offer has expired.'
    }
    return null
  })()

  const acceptBorrowOffer = () =>
    runStandardTransactionFlow(async () => {
      const fullOffer = await fetchOffer(offer.id)
      const pendingOfferOutpoint = resolvePendingOutpoint(fullOffer)
      if (!pendingOfferOutpoint) throw new Error('Pending offer UTXO not found')

      await syncWallet()
      const [blindedWalletUtxos, feeRate] = await Promise.all([
        getBlindedWalletUtxos(),
        fetchFeeRateSatPerKvb(),
      ])

      const principalUtxos = selectAssetUtxos(
        blindedWalletUtxos,
        principalAsset.id,
        offer.principal_amount,
        principalAsset.symbol,
      )

      const feeBudgetSats = estimateFeeBudgetSats(ACCEPT_WEIGHT_UNITS, feeRate)
      const feeUtxos = selectFeeUtxos(
        blindedWalletUtxos,
        lwkNetwork.policyAsset(),
        feeBudgetSats,
        feeRate,
      )
      const nftOutpoints = resolveNftOutpoints(fullOffer)
      if (!nftOutpoints) throw new Error('Offer NFT participants not found')
      const { lenderNft, borrowerNft } = nftOutpoints

      return acceptOffer({
        pendingOfferOutpoint,
        lenderNftOutpoint: lenderNft,
        borrowerNftReferenceOutpoint: borrowerNft,
        principalOutpoints: principalUtxos.map(utxoToOutpointString),
        feeOutpoints: feeUtxos.map(utxoToOutpointString),
      })
    })

  const { mutate, reset, data, status } = useMutation({
    mutationFn: acceptBorrowOffer,
    onSuccess: result => {
      void addPendingTx({
        txid: result.txid,
        kind: 'accept_offer',
        walletScriptPubkey: scriptPubkey ?? '',
        offerId: offer.id,
        previousOfferStatus: 'pending',
        expectedOfferStatus: 'active',
      })
    },
  })

  const { data: feeRate = FALLBACK_FEE_RATE_SAT_PER_KVB } = useQuery({
    queryKey: esploraQueryKeys.feeRate,
    queryFn: () => fetchFeeRateSatPerKvb(),
  })
  const feeBuffer =
    principalAsset.id === lwkNetwork.policyAsset().toString()
      ? estimateFeeBudgetSats(ACCEPT_WEIGHT_UNITS, feeRate)
      : 0n
  const principalBalance = BigInt(confirmedBalances[principalAsset.id] ?? 0)
  const insufficientBalance = principalBalance < offer.principal_amount + feeBuffer
  const collateralUsd = formatUsd(
    offer.collateral_amount,
    collateralAsset.decimals,
    collateralPriceUsd,
  )

  const txSummary = useMemo(
    () => [
      { label: 'Collateral', value: formatCollateralDisplay(offer.collateral_amount) },
      { label: 'Principal Supplied', value: formatPrincipalAmount(offer.principal_amount) },
      { label: 'Earn', value: formatPrincipalAmount(lenderNetInterest) },
      {
        label: offer.protocol_fee_rate > 0 ? 'APR After Fees' : 'APR',
        value: `${apr.toFixed(2)}%`,
      },
    ],
    [offer, formatCollateralDisplay, formatPrincipalAmount, lenderNetInterest, apr],
  )

  return (
    <OfferActionShell
      isOpen={isOpen}
      title={`Accept Offer #${truncateAddress(offer.id)}`}
      icon={{ Icon: PlusBoldIcon, tone: 'success' }}
      action={{
        label: unavailableReason
          ? 'Offer Unavailable'
          : insufficientBalance
            ? `Not Enough ${principalAsset.symbol}`
            : `Accept & Send ${formatPrincipalAmount(offer.principal_amount)}`,
        eyebrow: 'Accept Offer',
        summary: txSummary,
        status,
        disabled: insufficientBalance || unavailableReason !== null,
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
        {unavailableReason && (
          <CardAlert variant='warning' isFilled role='alert' description={unavailableReason} />
        )}
        {!unavailableReason && insufficientBalance && (
          <CardAlert
            variant='warning'
            isFilled
            description={`Not enough ${principalAsset.symbol}: you need ${formatPrincipalAmount(offer.principal_amount + feeBuffer)}${feeBuffer > 0n ? ' incl. network fee' : ''}, your wallet has ${formatPrincipalAmount(principalBalance)}.`}
          />
        )}
        {!unavailableReason && ltv !== null && ltv > 1 && (
          <CardAlert
            variant='danger'
            isFilled
            title={`Collateral covers only ${ltv > 100 ? '<1' : Math.floor(100 / ltv)}% of the amount to repay`}
            description='If the borrower repays nothing, the collateral is all you get.'
          />
        )}
        <ol className='bg-surface-secondary divide-separator flex flex-col divide-y rounded-xl p-4 text-base sm:p-6'>
          {[
            {
              when: 'Now',
              what: 'You send the loan to the borrower',
              icon: principalAsset.icon,
              amount: `−\u00A0${formatPrincipalAmount(offer.principal_amount)}`,
            },
            {
              when: dueShortDate
                ? `As the borrower repays, by ${dueShortDate}`
                : 'As the borrower repays',
              what: 'You withdraw it from your vault',
              icon: principalAsset.icon,
              amount: `+\u00A0${formatPrincipalAmount(getLenderPayout(offer))}`,
              amountClassName: 'text-success',
            },
            {
              when: 'If not repaid in time',
              what: 'You can take the collateral',
              icon: collateralAsset.icon,
              amount: formatCollateralDisplay(offer.collateral_amount),
              caption: collateralUsd && `≈ ${collateralUsd} at today's price`,
            },
          ].map(({ when, what, icon: AssetIcon, amount, amountClassName, caption }, index) => (
            <li
              key={what}
              className='flex flex-col gap-1 py-4.5 first:pt-1.5 last:pb-1.5 sm:flex-row sm:items-center sm:gap-3 sm:px-3'
            >
              <span className='flex min-w-0 items-center gap-3'>
                <span
                  aria-hidden='true'
                  className='bg-success-soft text-success-soft-foreground flex size-6 shrink-0 items-center justify-center rounded-full text-xs font-bold'
                >
                  {index + 1}
                </span>
                <span className='flex min-w-0 flex-col'>
                  <span className='text-muted'>{when}</span>
                  <span className='font-semibold'>{what}</span>
                </span>
              </span>
              <span className='ml-9 flex flex-col sm:ml-auto sm:items-end sm:whitespace-nowrap'>
                <span
                  className={`flex items-center gap-1.5 font-semibold ${amountClassName ?? ''}`}
                >
                  <AssetIcon className='size-6 shrink-0' />
                  {amount}
                </span>
                {caption && <span className='text-muted text-xs'>{caption}</span>}
              </span>
            </li>
          ))}
        </ol>
        {!unavailableReason && (
          <CardAlert
            variant='accent'
            isFilled
            description={`You can't get the ${formatPrincipalAmount(offer.principal_amount)} back early – only as the borrower repays.`}
          />
        )}
        <DetailsPanel
          title='Offer Details'
          rows={[
            {
              label:
                offer.protocol_fee_rate > 0
                  ? `You Earn After ${formatProtocolFeeRate(offer.protocol_fee_rate)} Protocol Fee`
                  : 'You Earn',
              value: `+ ${formatPrincipalAmount(lenderNetInterest)} · ${apr.toLocaleString(DISPLAY_LOCALE, { maximumFractionDigits: 2 })}% APR`,
              tooltip:
                offer.protocol_fee_rate > 0
                  ? `Your interest after the protocol takes ${formatProtocolFeeRate(offer.protocol_fee_rate)} of it.`
                  : 'Your interest on top of the loan.',
            },
            {
              label: 'Loan Deadline',
              value: dueDate
                ? `${formatDateTime(dueDate)}${timeLeft ? ` (${timeLeft} left)` : ''}`
                : '–',
            },
            {
              label: 'Loan Risk',
              tooltip:
                "LTV is the debt as a percentage of the collateral's value. The higher it is, the riskier the loan.",
              value:
                ltv === null ? (
                  '—'
                ) : (
                  <>
                    LTV {formatLtvPercent(ltv)}
                    <LoanRiskChip ltv={ltv} />
                  </>
                ),
            },
            ...(unavailableReason
              ? []
              : [
                  {
                    label: 'Your Wallet',
                    value: insufficientBalance ? (
                      <span className='text-danger'>{formatPrincipalAmount(principalBalance)}</span>
                    ) : (
                      <>
                        <span className='text-muted line-through'>
                          {formatAmount(principalBalance, principalAsset.decimals)}
                        </span>
                        <span className='text-muted'>→</span>
                        {formatPrincipalAmount(
                          principalBalance - offer.principal_amount - feeBuffer,
                        )}
                      </>
                    ),
                  },
                ]),
          ]}
        />
      </div>
    </OfferActionShell>
  )
}
