import { zodResolver } from '@hookform/resolvers/zod'
import { useMutation, useQuery } from '@tanstack/react-query'
import { useEffect, useMemo } from 'react'
import { Controller, useForm, useWatch } from 'react-hook-form'
import { z as zod } from 'zod'

import { FALLBACK_FEE_RATE_SAT_PER_KVB, fetchFeeRateSatPerKvb } from '@/api/esplora/fee'
import { useBlockHeight } from '@/api/esplora/hooks'
import { esploraQueryKeys } from '@/api/esplora/queryKeys'
import { fetchOffer } from '@/api/indexer/methods'
import type { OfferShort } from '@/api/indexer/schemas'
import {
  resolveActiveLenderVaultOutpoint,
  resolveActiveOutpoint,
  resolveActiveProtocolFeeVaultOutpoint,
  resolveBorrowerNftOutpoint,
} from '@/api/indexer/utils'
import CardAlert from '@/components/CardAlert'
import DetailsPanel from '@/components/DetailsPanel'
import HandArrowDownIcon from '@/components/icons/HandArrowDownIcon'
import AmountHeroCard from '@/components/modals/AmountHeroCard'
import OfferActionShell from '@/components/modals/OfferActionShell'
import { UiFieldLabel } from '@/components/ui/UiFieldLabel'
import { UiTextField } from '@/components/ui/UiTextField'
import { NETWORK_CONFIG } from '@/constants/network-config'
import { useFormatAmount } from '@/hooks/useFormatAmount'
import { usePartialRepayOffer } from '@/hooks/usePartialRepayOffer'
import { useStandardTransactionFlow } from '@/hooks/useStandardTransactionFlow'
import {
  estimateFeeBudgetSats,
  EXPLICIT_SIGNATURE_MAX_WEIGHT_TO_SATISFY,
  selectAssetUtxos,
  selectFeeUtxos,
  utxoToOutpointString,
} from '@/lwk/utxo'
import { useLwk } from '@/providers/lwk/useLwk'
import { usePendingTransactions } from '@/providers/pendingTransactions/usePendingTransactions'
import { useWallet } from '@/providers/wallet/useWallet'
import { LENDING_MAX_WEIGHT_TO_SATISFY } from '@/simplicity/lending/program'
import { getAlreadyUnlockedCollateral, getRepaymentSplit } from '@/simplicity/lending/utils'
import { toBigintAmount } from '@/utils/bigint'
import { DECIMAL_AMOUNT_RE, formatAmount, formatAmountInput } from '@/utils/format'
import { isOfferExpired } from '@/utils/offerActions'
import { getOfferFeeParams } from '@/utils/offers'
import { toUint64 } from '@/utils/uint'

const REPAY_WEIGHT_UNITS =
  LENDING_MAX_WEIGHT_TO_SATISFY.FullRepayment + EXPLICIT_SIGNATURE_MAX_WEIGHT_TO_SATISFY

const PRINCIPAL_AMOUNT_RE = new RegExp(
  `^\\d+(\\.\\d{1,${NETWORK_CONFIG.principalAsset.decimals}})?$`,
)

const principalAmountSchema = zod
  .string()
  .trim()
  .min(1, 'Enter an amount')
  .regex(DECIMAL_AMOUNT_RE, 'Enter a valid amount')
  .regex(PRINCIPAL_AMOUNT_RE, `Use up to ${NETWORK_CONFIG.principalAsset.decimals} decimal places`)
  .transform(value => toBigintAmount(value, NETWORK_CONFIG.principalAsset.decimals))

function createRepaySchema(
  currentDebt: bigint,
  spendable: bigint,
  terms: Parameters<typeof getRepaymentSplit>[0],
) {
  const { decimals, symbol } = NETWORK_CONFIG.principalAsset
  const formatPrincipal = (amount: bigint) => `${formatAmount(amount, decimals)} ${symbol}`
  const debt = toUint64(currentDebt, 'currentDebt')

  return zod.object({
    amount: principalAmountSchema.pipe(
      zod
        .bigint()
        .positive('Enter a positive amount')
        .max(currentDebt, `Amount exceeds the debt left to repay (${formatPrincipal(currentDebt)})`)
        .max(spendable, `Insufficient ${symbol} balance (${formatPrincipal(spendable)} available)`)
        .refine(
          amount =>
            amount > currentDebt ||
            getRepaymentSplit(terms, debt, toUint64(amount, 'amountToRepay')).lenderVaultAmount >
              0n,
          'Too small – the whole payment would go to the protocol fee',
        ),
    ),
  })
}

interface RepaySubmission {
  amount: bigint
  remainingDebt: bigint
  collateralReturned: bigint
}

interface RepayOfferModalProps {
  isOpen: boolean
  offer: OfferShort
  onClose: () => void
  onSuccess: () => void
}

export default function RepayOfferModal({
  isOpen,
  offer,
  onClose,
  onSuccess,
}: RepayOfferModalProps) {
  const { principalAsset } = NETWORK_CONFIG
  const { syncWallet, getBlindedWalletUtxos, scriptPubkey, confirmedBalances } = useWallet()
  const { lwkNetwork } = useLwk()
  const { partialRepayOffer } = usePartialRepayOffer()
  const runStandardTransactionFlow = useStandardTransactionFlow()
  const { addPendingTx } = usePendingTransactions()
  const { data: currentBlockHeight } = useBlockHeight()
  const { formatCollateralDisplay, formatPrincipalAmount } = useFormatAmount()

  const repayBorrowOffer = (amountToRepay: bigint) =>
    runStandardTransactionFlow(async () => {
      const fullOffer = await fetchOffer(offer.id)
      const activeOfferOutpoint = resolveActiveOutpoint(fullOffer)
      if (!activeOfferOutpoint) throw new Error('Active offer UTXO not found')

      const borrowerNftOutpoint = resolveBorrowerNftOutpoint(fullOffer)
      if (!borrowerNftOutpoint) throw new Error('Borrower NFT UTXO not found')

      await syncWallet()
      const [blindedWalletUtxos, feeRate] = await Promise.all([
        getBlindedWalletUtxos(),
        fetchFeeRateSatPerKvb(),
      ])

      const principalUtxos = selectAssetUtxos(
        blindedWalletUtxos,
        principalAsset.id,
        amountToRepay,
        principalAsset.symbol,
      )

      const feeBudgetSats = estimateFeeBudgetSats(REPAY_WEIGHT_UNITS, feeRate)
      const feeUtxos = selectFeeUtxos(
        blindedWalletUtxos,
        lwkNetwork.policyAsset(),
        feeBudgetSats,
        feeRate,
      )

      return partialRepayOffer({
        activeOfferOutpoint,
        createOfferTxid: fullOffer.created_at_txid,
        borrowerNftOutpoint,
        amountToRepay: amountToRepay.toString(),
        currentDebt: fullOffer.current_debt.toString(),
        lenderVaultOutpoint: resolveActiveLenderVaultOutpoint(fullOffer) ?? undefined,
        protocolFeeVaultOutpoint: resolveActiveProtocolFeeVaultOutpoint(fullOffer) ?? undefined,
        principalOutpoints: principalUtxos.map(utxoToOutpointString),
        feeOutpoints: feeUtxos.map(utxoToOutpointString),
      })
    })

  const { mutate, reset, data, status, variables } = useMutation({
    mutationFn: (submission: RepaySubmission) => repayBorrowOffer(submission.amount),
    onSuccess: (result, submission) => {
      void addPendingTx({
        txid: result.txid,
        kind: 'repay_offer',
        walletScriptPubkey: scriptPubkey ?? '',
        offerId: offer.id,
        previousOfferStatus: 'active',
        amount: submission.amount,
      })
    },
  })

  const { data: feeRate = FALLBACK_FEE_RATE_SAT_PER_KVB } = useQuery({
    queryKey: esploraQueryKeys.feeRate,
    queryFn: () => fetchFeeRateSatPerKvb(),
  })
  const feeBuffer =
    principalAsset.id === lwkNetwork.policyAsset().toString()
      ? estimateFeeBudgetSats(REPAY_WEIGHT_UNITS, feeRate)
      : 0n
  const principalBalance = BigInt(confirmedBalances[principalAsset.id] ?? 0)
  const spendable = principalBalance > feeBuffer ? principalBalance - feeBuffer : 0n
  const maxAmount = spendable < offer.current_debt ? spendable : offer.current_debt

  const offerParameters = useMemo(
    () => ({
      ...getOfferFeeParams(offer),
      collateralAmount: toUint64(offer.collateral_amount, 'collateralAmount'),
    }),
    [offer],
  )
  const getCollateralReturned = (remainingDebt: bigint) =>
    getAlreadyUnlockedCollateral(offerParameters, toUint64(remainingDebt, 'remainingDebt')) -
    getAlreadyUnlockedCollateral(offerParameters, toUint64(offer.current_debt, 'currentDebt'))

  const resolver = useMemo(
    () => zodResolver(createRepaySchema(offer.current_debt, spendable, offerParameters)),
    [offer.current_debt, spendable, offerParameters],
  )
  const {
    control,
    handleSubmit,
    trigger,
    getValues,
    reset: resetForm,
    formState: { isValid },
  } = useForm({
    resolver,
    mode: 'all',
    defaultValues: { amount: '' },
  })

  useEffect(() => {
    if (getValues('amount')) void trigger('amount')
  }, [resolver, getValues, trigger])

  const parsedAmount = principalAmountSchema.safeParse(useWatch({ control, name: 'amount' }))
  const enteredAmount = parsedAmount.success ? parsedAmount.data : 0n
  const remainingDebt =
    enteredAmount > 0n && enteredAmount <= offer.current_debt
      ? offer.current_debt - enteredAmount
      : null
  const collateralReturned = remainingDebt === null ? null : getCollateralReturned(remainingDebt)
  const actionLabel = !isValid
    ? 'Repay'
    : enteredAmount === offer.current_debt
      ? 'Repay in Full'
      : `Repay ${formatPrincipalAmount(enteredAmount)}`

  const txSummary = useMemo(
    () =>
      variables
        ? [
            { label: 'Repaid', value: formatPrincipalAmount(variables.amount) },
            { label: 'Remaining Debt', value: formatPrincipalAmount(variables.remainingDebt) },
            {
              label: 'Collateral Returned',
              value: formatCollateralDisplay(variables.collateralReturned),
            },
          ]
        : [],
    [variables, formatPrincipalAmount, formatCollateralDisplay],
  )

  return (
    <OfferActionShell
      isOpen={isOpen}
      title='Repay'
      icon={{ Icon: HandArrowDownIcon, tone: 'accent' }}
      action={{
        label: actionLabel,
        variant: 'primary',
        eyebrow: 'Repay Loan',
        summary: txSummary,
        status,
        disabled: !isValid,
        txid: data?.txid,
        onConfirm: () =>
          void handleSubmit(({ amount }) => {
            const debtAfter = offer.current_debt - amount
            mutate({
              amount,
              remainingDebt: debtAfter,
              collateralReturned: getCollateralReturned(debtAfter),
            })
          })(),
      }}
      onClose={() => {
        reset()
        resetForm()
        onClose()
      }}
      onSuccess={onSuccess}
    >
      <div className='text-foreground flex flex-col gap-8'>
        <AmountHeroCard
          label='Left to Repay'
          tooltip='What you still owe, interest included.'
          icon={principalAsset.icon}
          value={formatAmount(offer.current_debt, principalAsset.decimals)}
          unit={principalAsset.symbol}
        />
        {offer.status === 'liquidated' && (
          <CardAlert
            variant='warning'
            isFilled
            role='alert'
            description="The lender has liquidated the loan, so it can't be repaid anymore."
          />
        )}
        {offer.status === 'active' && isOfferExpired(offer, currentBlockHeight) && (
          <CardAlert
            variant='danger'
            isFilled
            title='The deadline has passed'
            description={`Repay the full ${formatPrincipalAmount(offer.current_debt)} to keep your collateral. If you repay only a part, the lender can still take the collateral that's left.`}
          />
        )}
        <section className='bg-surface-secondary flex flex-col gap-6 rounded-xl p-6'>
          <h4 className='text-muted text-xs'>Repay Details</h4>
          <Controller
            control={control}
            name='amount'
            render={({ field, fieldState }) => (
              <UiTextField
                label={<UiFieldLabel required>Repayment Amount</UiFieldLabel>}
                placeholder='0.00'
                value={field.value}
                onChange={field.onChange}
                onBlur={field.onBlur}
                endContent={principalAsset.symbol}
                onMax={() => field.onChange(formatAmountInput(maxAmount, principalAsset.decimals))}
                isMaxDisabled={maxAmount === 0n || enteredAmount === maxAmount}
                errorMessage={fieldState.error?.message}
              />
            )}
          />
        </section>
        <DetailsPanel
          title='After This Payment'
          rows={[
            {
              label: 'Remaining Debt',
              value: remainingDebt === null ? '—' : formatPrincipalAmount(remainingDebt),
            },
            {
              label: 'Returned to You',
              value:
                collateralReturned === null ? (
                  '—'
                ) : (
                  <span className='text-success'>
                    + {formatCollateralDisplay(collateralReturned)}
                  </span>
                ),
            },
            {
              label: 'Your Wallet',
              value:
                remainingDebt === null || enteredAmount > spendable ? (
                  formatPrincipalAmount(principalBalance)
                ) : (
                  <>
                    <span className='text-muted line-through'>
                      {formatAmount(principalBalance, principalAsset.decimals)}
                    </span>
                    <span className='text-muted'>→</span>
                    {formatPrincipalAmount(principalBalance - enteredAmount - feeBuffer)}
                  </>
                ),
            },
          ]}
        />
      </div>
    </OfferActionShell>
  )
}
