import type { AssetAmount, OfferShort } from '@/api/indexer/schemas'
import { BLOCKS_PER_DAY, BLOCKS_PER_YEAR } from '@/constants/blocks'
import { NETWORK_CONFIG } from '@/constants/network-config'
import {
  BPS_DIVISOR,
  HIGH_RISK_LTV,
  MAX_LTV,
  MAX_LTV_BAR_POSITION,
  MEDIUM_RISK_LTV,
  PROTOCOL_FEE_BPS,
} from '@/constants/offers'
import { getTotalFee, getTotalProtocolFee } from '@/simplicity/lending/utils'

import { DISPLAY_LOCALE, formatBlocksDuration, formatTermLeft } from './format'
import { normalizeHex } from './hex'
import { toUint16, toUint64 } from './uint'

export function calcInterest(principal: bigint, bps: number): bigint {
  return (principal * BigInt(Math.round(bps))) / BPS_DIVISOR
}

export function computeProtocolFee(feeBaseUnits: bigint): bigint {
  return (feeBaseUnits * BigInt(PROTOCOL_FEE_BPS)) / BPS_DIVISOR
}

export function getOfferFeeParams(offer: OfferShort) {
  return {
    principalAmount: toUint64(offer.principal_amount, 'principalAmount'),
    principalInterestRate: toUint16(offer.interest_rate, 'principalInterestRate'),
    protocolFeeRate: toUint16(offer.protocol_fee_rate, 'protocolFeeRate'),
  }
}

export function formatProtocolFeeRate(protocolFeeRate: number): string {
  return `${(protocolFeeRate / 100).toLocaleString(DISPLAY_LOCALE, { maximumFractionDigits: 2 })}%`
}

export function getProtocolFeeLabel(protocolFeeRate: number): string {
  return `Protocol Fee (${formatProtocolFeeRate(protocolFeeRate)})`
}

export function getProtocolFeeTooltip(protocolFeeRate: number): string {
  return `${formatProtocolFeeRate(protocolFeeRate)} of the lender fee\ngoes to the protocol.`
}

export function getProtocolFeeNote(protocolFeeRate: number): string {
  return protocolFeeRate > 0
    ? `after the ${formatProtocolFeeRate(protocolFeeRate)} protocol fee`
    : 'with no protocol fee'
}

export function getLenderNetInterest(offer: OfferShort): bigint {
  const feeParams = getOfferFeeParams(offer)
  return getTotalFee(feeParams) - getTotalProtocolFee(feeParams)
}

export function bpsToPercent(bps: number): string {
  return `${(bps / 100).toFixed(2)}%`
}

export function daysToBlocks(days: number): number {
  return days * BLOCKS_PER_DAY
}

export function feeToBps(feeBaseUnits: bigint, principalBaseUnits: bigint): number {
  if (principalBaseUnits <= 0n) return 0
  return Number((feeBaseUnits * BPS_DIVISOR) / principalBaseUnits)
}

export function computeApr(bps: number, loanDurationBlocks: number): number {
  if (loanDurationBlocks <= 0) return 0
  return (bps / Number(BPS_DIVISOR)) * (BLOCKS_PER_YEAR / loanDurationBlocks) * 100
}

export function computeAprAfterFees(
  bps: number,
  loanDurationBlocks: number,
  protocolFeeRate: number,
): number {
  const lenderShareBps = Number(BPS_DIVISOR) - protocolFeeRate
  return computeApr((bps * lenderShareBps) / Number(BPS_DIVISOR), loanDurationBlocks)
}

export function computeLtv({
  debt,
  debtDecimals,
  collateral,
  collateralDecimals,
  collateralUsd,
}: {
  debt: bigint
  debtDecimals: number
  collateral: bigint
  collateralDecimals: number
  collateralUsd: number | null
}): number | null {
  if (collateralUsd === null || collateral <= 0n) return null
  const debtValue = Number(debt) / 10 ** debtDecimals
  const collateralValue = (Number(collateral) / 10 ** collateralDecimals) * collateralUsd
  return debtValue / collateralValue
}

export function getLenderPayout(offer: OfferShort): bigint {
  return offer.principal_amount + getLenderNetInterest(offer)
}

export function formatLtvPercent(ltv: number): string {
  return `${Math.floor(ltv * 100).toLocaleString(DISPLAY_LOCALE)}%`
}

export function getOfferLtv(offer: OfferShort, collateralPriceUsd: number | null): number | null {
  return computeLtv({
    debt: offer.current_debt,
    debtDecimals: NETWORK_CONFIG.principalAsset.decimals,
    collateral: offer.collateral_remaining,
    collateralDecimals: NETWORK_CONFIG.collateralAsset.decimals,
    collateralUsd: collateralPriceUsd,
  })
}

export type LoanRiskLevel = 'low' | 'medium' | 'high' | 'veryHigh' | 'critical'

export function getLoanRiskLevel(ltv: number): LoanRiskLevel {
  if (ltv >= 1) return 'critical'
  if (ltv > MAX_LTV) return 'veryHigh'
  if (ltv >= HIGH_RISK_LTV) return 'high'
  if (ltv >= MEDIUM_RISK_LTV) return 'medium'
  return 'low'
}

export function getLtvBarPosition(ltv: number): number {
  if (ltv >= 1) return 100
  if (ltv <= MAX_LTV) return (ltv / MAX_LTV) * MAX_LTV_BAR_POSITION
  return MAX_LTV_BAR_POSITION + ((ltv - MAX_LTV) / (1 - MAX_LTV)) * (100 - MAX_LTV_BAR_POSITION)
}

export function getLtvThresholdPrice({
  debt,
  debtDecimals,
  collateral,
  collateralDecimals,
  ltv,
}: {
  debt: bigint
  debtDecimals: number
  collateral: bigint
  collateralDecimals: number
  ltv: number
}): number | null {
  if (collateral <= 0n) return null
  const debtValue = Number(debt) / 10 ** debtDecimals
  const collateralValue = Number(collateral) / 10 ** collateralDecimals
  return debtValue / (ltv * collateralValue)
}

export function getOfferTermLeft(offer: OfferShort, currentBlockHeight: number): number {
  return offer.loan_expiration_height - currentBlockHeight
}

export function formatOfferTimeLeft(offer: OfferShort, currentBlockHeight: number): string | null {
  const blocksLeft = getOfferTermLeft(offer, currentBlockHeight)
  return currentBlockHeight > 0 && blocksLeft > 0 ? formatBlocksDuration(blocksLeft) : null
}

export function formatOfferTermLeft(offer: OfferShort, currentBlockHeight: number | null): string {
  const isOpen = offer.status === 'pending' || offer.status === 'active'
  if (!currentBlockHeight || !isOpen) return '–'
  const blocksLeft = getOfferTermLeft(offer, currentBlockHeight)
  return offer.status === 'active' && blocksLeft <= 0 ? 'Overdue' : formatTermLeft(blocksLeft)
}

export function findAssetAmount(amounts: AssetAmount[], assetId: string): bigint {
  return amounts.find(a => normalizeHex(a.asset) === normalizeHex(assetId))?.amount ?? 0n
}
