import { BPS_DIVISOR } from '@/constants/offers'
import { minUint64, toUint64, type Uint16, type Uint64 } from '@/utils/uint'

interface TotalAmountToRepayParams {
  principalAmount: Uint64
  principalInterestRate: Uint16
}

export function getTotalAmountToRepay(params: TotalAmountToRepayParams): Uint64 {
  return toUint64(
    params.principalAmount +
      (params.principalAmount * BigInt(params.principalInterestRate)) / BPS_DIVISOR,
    'totalAmountToRepay',
  )
}

export function getTotalFee(params: TotalAmountToRepayParams): Uint64 {
  return toUint64(
    (params.principalAmount * BigInt(params.principalInterestRate)) / BPS_DIVISOR,
    'totalFee',
  )
}

interface ProtocolFeeParams extends TotalAmountToRepayParams {
  protocolFeeRate: Uint16
}

export function getProtocolFee(feeAmount: Uint64, protocolFeeRate: Uint16): Uint64 {
  return toUint64((feeAmount * BigInt(protocolFeeRate)) / BPS_DIVISOR, 'protocolFee')
}

export function getTotalProtocolFee(params: ProtocolFeeParams): Uint64 {
  return getProtocolFee(getTotalFee(params), params.protocolFeeRate)
}

interface RepaymentSplit {
  protocolFee: Uint64
  lenderVaultAmount: Uint64
}

export function getRepaymentSplit(
  params: ProtocolFeeParams,
  currentDebt: Uint64,
  amountToRepay: Uint64,
): RepaymentSplit {
  const totalFee = getTotalFee(params)
  const alreadyRepaidAmountBefore = toUint64(
    getTotalAmountToRepay(params) - currentDebt,
    'alreadyRepaidAmountBefore',
  )
  const alreadyRepaidAmountAfter = toUint64(
    alreadyRepaidAmountBefore + amountToRepay,
    'alreadyRepaidAmountAfter',
  )
  const protocolFee = toUint64(
    getProtocolFee(
      toUint64(minUint64(totalFee, alreadyRepaidAmountAfter), 'alreadyRepaidFeeAfter'),
      params.protocolFeeRate,
    ) -
      getProtocolFee(
        toUint64(minUint64(totalFee, alreadyRepaidAmountBefore), 'alreadyRepaidFeeBefore'),
        params.protocolFeeRate,
      ),
    'protocolFeeRepaidNow',
  )
  return {
    protocolFee,
    lenderVaultAmount: toUint64(amountToRepay - protocolFee, 'additionalLenderVaultAmount'),
  }
}

interface CollateralForPrincipalParams extends TotalAmountToRepayParams {
  collateralAmount: Uint64
}

export function getCollateralForPrincipal(
  params: CollateralForPrincipalParams,
  principalAmount: Uint64,
): Uint64 {
  return toUint64(
    (principalAmount * params.collateralAmount) / getTotalAmountToRepay(params),
    'collateralForPrincipal',
  )
}

export function getAlreadyUnlockedCollateral(
  params: CollateralForPrincipalParams,
  currentDebt: Uint64,
): Uint64 {
  const alreadyRepaidAmount = toUint64(
    getTotalAmountToRepay(params) - currentDebt,
    'alreadyRepaidAmount',
  )
  return getCollateralForPrincipal(params, alreadyRepaidAmount)
}

export type OfferRepaymentPhase =
  | 'NoRepayments'
  | 'RepayingOfferFee'
  | 'RepayingPrincipal'
  | 'Repaid'

export function getRepaymentPhase(
  params: TotalAmountToRepayParams,
  currentDebt: Uint64,
): OfferRepaymentPhase {
  const totalAmountToRepay = getTotalAmountToRepay(params)
  if (currentDebt >= totalAmountToRepay) return 'NoRepayments'
  if (currentDebt === 0n) return 'Repaid'

  const totalFee = getTotalFee(params)
  const repaidAmount = totalAmountToRepay - currentDebt

  return totalFee > repaidAmount ? 'RepayingOfferFee' : 'RepayingPrincipal'
}
