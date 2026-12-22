import type { OfferShort } from '@/api/indexer/schemas'
import { REPAYMENT_DUE_THRESHOLD_BLOCKS } from '@/constants/offers'

import { truncateAddress } from './format'
import { isOfferExpired, type OfferAction, resolveOfferAction } from './offerActions'
import { getOfferTermLeft } from './offers'

type OfferActionKey = Exclude<OfferAction, 'accept' | 'none'>

export interface OfferNotification {
  offer: OfferShort
  kind: OfferActionKey
  variant: 'accent' | 'warning' | 'danger'
  title: string
  description: string
  actionLabel: string
}

interface NotificationMeta {
  variant: 'accent' | 'warning'
  title: string
  actionLabel: string
  priority: number
  describe: (id: string) => string
}

const NOTIFICATION_META: Record<OfferActionKey, NotificationMeta> = {
  liquidate: {
    variant: 'warning',
    title: 'Loan Overdue',
    actionLabel: 'Liquidate',
    priority: 0,
    describe: id => `The borrower missed the deadline. You can now liquidate loan #${id}.`,
  },
  'withdraw-all': {
    variant: 'accent',
    title: 'Repayment Available',
    actionLabel: 'Withdraw Now',
    priority: 1,
    describe: id => `Loan #${id} is fully repaid. You can now withdraw everything.`,
  },
  'claim-principal': {
    variant: 'accent',
    title: 'Principal Available',
    actionLabel: 'Claim Now',
    priority: 0,
    describe: id => `Loan #${id} is funded. You can now claim your principal.`,
  },
  cancel: {
    variant: 'warning',
    title: 'Offer Expired',
    actionLabel: 'Cancel',
    priority: 1,
    describe: id => `Nobody accepted offer #${id}. Cancel it to get your collateral back.`,
  },
  repay: {
    variant: 'warning',
    title: 'Repayment Due Soon',
    actionLabel: 'Repay Now',
    priority: 2,
    describe: id => `Repay loan #${id} before the deadline to keep your collateral.`,
  },
}

function shouldNotify(
  action: OfferActionKey,
  offer: OfferShort,
  currentBlockHeight: number | undefined,
): boolean {
  switch (action) {
    case 'withdraw-all':
    case 'claim-principal':
    case 'liquidate':
      return true
    case 'cancel':
      return currentBlockHeight !== undefined && currentBlockHeight > offer.loan_expiration_height
    case 'repay': {
      if (currentBlockHeight === undefined) return false
      const termLeft = getOfferTermLeft(offer, currentBlockHeight)
      return termLeft < REPAYMENT_DUE_THRESHOLD_BLOCKS
    }
  }
}

function getDangerContent(
  offer: OfferShort,
  action: OfferActionKey,
  currentBlockHeight: number | undefined,
): Pick<OfferNotification, 'title' | 'description'> | null {
  const id = truncateAddress(offer.id)
  if (action === 'claim-principal' && offer.status === 'liquidated') {
    return {
      title: 'Collateral Liquidated',
      description: `The lender took your collateral. You can still claim loan #${id}.`,
    }
  }
  if (currentBlockHeight === undefined || !isOfferExpired(offer, currentBlockHeight)) return null
  switch (action) {
    case 'claim-principal':
      return {
        title: 'Repayment Overdue',
        description: `Claim loan #${id}, then repay it to keep your collateral.`,
      }
    case 'repay':
      return {
        title: 'Repayment Overdue',
        description: `Repay loan #${id} before the lender takes your collateral.`,
      }
    default:
      return null
  }
}

function toNotification(
  offer: OfferShort,
  action: OfferActionKey,
  currentBlockHeight: number | undefined,
): OfferNotification {
  const meta = NOTIFICATION_META[action]
  const dangerContent = getDangerContent(offer, action, currentBlockHeight)

  return {
    offer,
    kind: action,
    variant: dangerContent ? 'danger' : meta.variant,
    title: dangerContent?.title ?? meta.title,
    description: dangerContent?.description ?? meta.describe(truncateAddress(offer.id)),
    actionLabel: meta.actionLabel,
  }
}

export function buildOfferNotifications(
  offers: OfferShort[],
  scriptPubkey: string | null,
  currentBlockHeight: number | undefined,
): OfferNotification[] {
  const list: OfferNotification[] = []
  for (const offer of offers) {
    const action = resolveOfferAction(offer, scriptPubkey, currentBlockHeight ?? 0)
    if (action === 'accept' || action === 'none') continue
    if (shouldNotify(action, offer, currentBlockHeight)) {
      list.push(toNotification(offer, action, currentBlockHeight))
    }
  }
  return list.sort(
    (a, b) => NOTIFICATION_META[a.kind].priority - NOTIFICATION_META[b.kind].priority,
  )
}
