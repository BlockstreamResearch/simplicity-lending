import { useMemo } from 'react'

import { useBlockHeight } from '@/api/esplora/hooks'
import type { OfferShort } from '@/api/indexer/schemas'
import { useAssetPriceUsd } from '@/api/prices/hooks'
import BalanceCard from '@/components/BalanceCard'
import DetailsPanel, { type DetailRow } from '@/components/DetailsPanel'
import LoanRiskChip from '@/components/LoanRiskChip'
import { NETWORK_CONFIG } from '@/constants/network-config'
import { APR_TOOLTIP } from '@/constants/offers'
import { useFormatAmount } from '@/hooks/useFormatAmount'
import { useWallet } from '@/providers/wallet/useWallet'
import { getTotalProtocolFee } from '@/simplicity/lending/utils'
import { truncateAddress } from '@/utils/format'
import {
  computeApr,
  formatLtvPercent,
  formatOfferTermLeft,
  getLenderNetInterest,
  getOfferFeeParams,
  getOfferLtv,
  getProtocolFeeLabel,
  getProtocolFeeNote,
  getProtocolFeeTooltip,
} from '@/utils/offers'

interface OfferDetailsBodyProps {
  offer: OfferShort
  highlightTerm?: boolean
  showBalance?: boolean
}

export default function OfferDetailsBody({
  offer,
  highlightTerm,
  showBalance = true,
}: OfferDetailsBodyProps) {
  const { principalAsset, collateralAsset } = NETWORK_CONFIG
  const { confirmedBalances, pendingBalances, isReady } = useWallet()
  const { formatCollateralDisplay, formatPrincipalAmount } = useFormatAmount()
  const { data: currentBlockHeight } = useBlockHeight()
  const collateralUsd = useAssetPriceUsd(collateralAsset.id)

  const loanInfoRows = useMemo<DetailRow[]>(() => {
    const loanDurationBlocks = offer.loan_expiration_height - offer.created_at_height
    const borrower = offer.participants.find(p => p.participant_type === 'borrower')
    const ltv = getOfferLtv(offer, collateralUsd)

    const rows: DetailRow[] = [
      {
        label: 'Offer ID',
        value: truncateAddress(offer.id),
        copyValue: offer.id,
        tooltip: 'The unique identifier of this offer in the system.',
      },
      {
        label: 'Collateral Amount',
        value: formatCollateralDisplay(offer.collateral_amount),
        tooltip: `The ${NETWORK_CONFIG.collateralAsset.symbol} you locked as collateral for this loan.`,
      },
      {
        label: 'Loan Amount',
        value: formatPrincipalAmount(offer.principal_amount),
        tooltip: `The ${NETWORK_CONFIG.principalAsset.symbol} you borrowed and now repay.`,
      },
      {
        label: 'Expected Earning',
        value: formatPrincipalAmount(getLenderNetInterest(offer)),
        tooltip: `The interest you earn when the borrower repays this loan, ${getProtocolFeeNote(offer.protocol_fee_rate)}.`,
      },
      ...(offer.protocol_fee_rate > 0
        ? [
            {
              label: getProtocolFeeLabel(offer.protocol_fee_rate),
              value: formatPrincipalAmount(getTotalProtocolFee(getOfferFeeParams(offer))),
              tooltip: getProtocolFeeTooltip(offer.protocol_fee_rate),
              multilineTooltip: true,
            },
          ]
        : []),
      {
        label: 'APR',
        value: `${computeApr(offer.interest_rate, loanDurationBlocks).toFixed(2)}%`,
        tooltip: APR_TOOLTIP,
      },
      {
        label: 'LTV & Risk Level',
        value:
          ltv === null ? (
            '—'
          ) : (
            <>
              {formatLtvPercent(ltv)}
              <LoanRiskChip ltv={ltv} />
            </>
          ),
        tooltip:
          "The unpaid debt as a percentage of the collateral's value. Higher percentage means higher risk.",
      },
    ]

    if (borrower) {
      rows.push({
        label: 'Borrower ID',
        value: truncateAddress(borrower.script_pubkey),
        tooltip: 'The Liquid address of the borrower who took this loan.',
      })
    }

    return rows
  }, [offer, formatCollateralDisplay, formatPrincipalAmount, collateralUsd])

  const termRows = useMemo<DetailRow[]>(
    () => [
      {
        label: 'Term Left',
        value: formatOfferTermLeft(offer, currentBlockHeight),
        tooltip: 'Time left to repay before the loan is due.',
      },
      {
        label: 'Current Block',
        value: String(currentBlockHeight),
        tooltip: 'The latest Liquid block.',
      },
      {
        label: 'Repayment Due',
        value: String(offer.loan_expiration_height),
        tooltip: 'When your repayment is due by.',
      },
      {
        label: 'Time to Liquidation',
        value: `${Math.max(0, offer.loan_expiration_height - currentBlockHeight)} Blocks`,
        tooltip: "Time left before the lender can claim your collateral if it's unpaid.",
      },
    ],
    [offer, currentBlockHeight],
  )

  return (
    <div className='flex flex-col gap-6'>
      {showBalance && isReady && (
        <BalanceCard
          asset={principalAsset}
          amount={BigInt(confirmedBalances[principalAsset.id] ?? 0)}
          pendingAmount={BigInt(pendingBalances[principalAsset.id] ?? 0)}
        />
      )}
      <DetailsPanel title='Loan info' rows={loanInfoRows} />
      <DetailsPanel title='Term' rows={termRows} bordered={highlightTerm} />
    </div>
  )
}
