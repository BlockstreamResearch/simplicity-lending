import type { MutationStatus } from '@tanstack/react-query'
import { type ComponentType, type ReactNode, type SVGProps, useState } from 'react'

import {
  TransactionBody,
  TransactionStatusTitle,
  type TransactionSummaryRow,
} from '@/components/TransactionModal'
import { UiButton, type UiButtonProps } from '@/components/ui/UiButton'
import { UiModal } from '@/components/ui/UiModal'
import { useTxStatus } from '@/hooks/useTxStatus'
import { usePendingTransactions } from '@/providers/pendingTransactions/usePendingTransactions'

export interface OfferAction {
  label: string
  variant?: UiButtonProps['variant']
  eyebrow: string
  summary: TransactionSummaryRow[]
  status: MutationStatus
  disabled?: boolean
  txid?: string
  onConfirm: () => void
}

const ICON_TONE_CONFIG = {
  accent: 'bg-accent-soft text-accent-soft-foreground',
  success: 'bg-success-soft text-success-soft-foreground',
  danger: 'bg-danger-soft text-danger-soft-foreground',
} as const

interface OfferActionShellProps {
  isOpen: boolean
  title: string
  icon?: {
    Icon: ComponentType<SVGProps<SVGSVGElement>>
    tone: keyof typeof ICON_TONE_CONFIG
  }
  chip?: ReactNode
  action?: OfferAction
  onClose: () => void
  onSuccess?: () => void
  children: ReactNode
}

interface ActionView {
  isTxActive: boolean
  status: MutationStatus
  eyebrow: string
  summary: TransactionSummaryRow[]
  txid?: string
}

interface ClosingSnapshot {
  view: ActionView
  tx: ReturnType<typeof useTxStatus>
}

const EMPTY_SUMMARY: TransactionSummaryRow[] = []

function deriveView(action: OfferAction | undefined): ActionView {
  return {
    isTxActive: action !== undefined && action.status !== 'idle',
    status: action?.status ?? 'idle',
    eyebrow: action?.eyebrow ?? '',
    summary: action?.summary ?? EMPTY_SUMMARY,
    txid: action?.txid,
  }
}

// TODO: Consider replacing with UiModal + proper component decomposition (details, tx status) inside each action modal
export default function OfferActionShell({
  isOpen,
  title,
  icon,
  chip,
  action,
  onClose,
  onSuccess,
  children,
}: OfferActionShellProps) {
  const { addSurfaceToast } = usePendingTransactions()
  const liveView = deriveView(action)
  const liveTx = useTxStatus(action?.status === 'success' ? action.txid : null)

  const [closing, setClosing] = useState<ClosingSnapshot | null>(null)
  const [wasOpen, setWasOpen] = useState(isOpen)
  if (isOpen !== wasOpen) {
    setWasOpen(isOpen)
    if (isOpen && closing) setClosing(null)
  }

  const view = closing?.view ?? liveView
  const { status: txStatus, confirmations, isComplete } = closing?.tx ?? liveTx

  const isProcessing = action?.status === 'pending'

  const handleOpenChange = (open: boolean) => {
    if (open) return
    if (liveView.isTxActive) setClosing({ view: liveView, tx: liveTx })
    if (action?.status === 'success') onSuccess?.()
    if (action?.txid) addSurfaceToast(action.txid)
    onClose()
  }

  return (
    <UiModal
      isOpen={isOpen}
      onOpenChange={handleOpenChange}
      isDismissable={!isProcessing}
      showCloseButton={!isProcessing}
      dialogClassName='max-w-162'
      title={
        <span key={view.isTxActive ? 'tx' : 'form'} className='animate-modal-view-in block'>
          {view.isTxActive ? (
            <TransactionStatusTitle
              status={view.status}
              eyebrow={view.eyebrow}
              isComplete={isComplete}
            />
          ) : (
            <span className='flex items-center gap-3'>
              {icon && (
                <span
                  aria-hidden='true'
                  className={`flex size-9 shrink-0 items-center justify-center rounded-full ${ICON_TONE_CONFIG[icon.tone]}`}
                >
                  <icon.Icon className='size-4' />
                </span>
              )}
              {title}
              {chip}
            </span>
          )}
        </span>
      }
      footer={
        view.isTxActive ? (
          <UiButton
            className='w-full'
            size='lg'
            variant='primary'
            isDisabled={isProcessing}
            onPress={() => handleOpenChange(false)}
          >
            {view.status === 'success' ? 'Done' : 'Close'}
          </UiButton>
        ) : action ? (
          <UiButton
            className='w-full'
            size='lg'
            variant={action.variant ?? 'primary'}
            isDisabled={action.disabled}
            onPress={action.onConfirm}
          >
            {action.label}
          </UiButton>
        ) : undefined
      }
    >
      <div key={view.isTxActive ? 'tx' : 'form'} className='animate-modal-view-in block'>
        {view.isTxActive ? (
          <TransactionBody
            status={view.status}
            summary={view.summary}
            txid={view.txid}
            txStatus={txStatus}
            confirmations={confirmations}
          />
        ) : (
          children
        )}
      </div>
    </UiModal>
  )
}
