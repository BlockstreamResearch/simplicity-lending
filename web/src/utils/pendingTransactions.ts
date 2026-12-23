import { NETWORK_CONFIG } from '@/constants/network-config'
import type { PendingTxKind, PendingTxRecord } from '@/providers/pendingTransactions/types'

export function getOfferPendingTx(
  offerId: string,
  pendingTxs: PendingTxRecord[],
): PendingTxRecord | null {
  return pendingTxs.find(tx => tx.offerId === offerId && tx.confirmationStatus !== 'failed') ?? null
}

export function getMempoolBlockingTx(pendingTxs: PendingTxRecord[]): PendingTxRecord | null {
  return pendingTxs.find(tx => tx.confirmationStatus === 'processing') ?? null
}

export function getProcessingTxids(pendingTxs: PendingTxRecord[]): string[] {
  return pendingTxs.filter(tx => tx.confirmationStatus === 'processing').map(tx => tx.txid)
}

const STUCK_TX_RETRY_AFTER_MS = 3 * 60_000

export function isBlockingTxStuck(record: PendingTxRecord, now: number): boolean {
  return now - record.createdAt > STUCK_TX_RETRY_AFTER_MS
}

export const PENDING_TX_KIND_LABEL: Record<PendingTxKind, string> = {
  split_coin: `Split ${NETWORK_CONFIG.collateralAsset.symbol}`,
  create_offer: 'Create offer',
  accept_offer: 'Accept offer',
  cancel_offer: 'Cancel offer',
  claim_principal: 'Claim principal',
  repay_offer: 'Repay loan',
  claim_interest: 'Withdraw repayments',
  withdraw_part: 'Withdraw from vault',
  liquidate_offer: 'Liquidate offer',
}

export function getConfirmationProgressText(record: PendingTxRecord): string {
  switch (record.confirmationStatus) {
    case 'processing':
      return record.confirmations === null ? 'Broadcasted' : '0/2 confirmations'
    case 'confirmed':
      return '1/2 confirmations'
    case 'finalized':
      return '2/2 confirmed'
    case 'failed':
      return record.errorMessage ?? 'Failed to track transaction'
  }
}
