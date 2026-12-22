import type { ReactNode } from 'react'

import CopyButton from '@/components/CopyButton'
import InfoTooltip from '@/components/InfoTooltip'

export interface DetailRow {
  label: string
  value: ReactNode
  copyValue?: string
  tooltip?: string
  multilineTooltip?: boolean
}

interface DetailsPanelProps {
  title?: string
  rows: DetailRow[]
  bordered?: boolean
}

export default function DetailsPanel({ title, rows, bordered }: DetailsPanelProps) {
  return (
    <section
      className={`bg-surface-secondary flex flex-col gap-3 rounded-xl p-6 ${
        bordered ? 'border-danger border' : ''
      }`}
    >
      {title && <h4 className='text-muted text-xs'>{title}</h4>}
      <div className='flex flex-col'>
        {rows.map((row, i) => (
          <div
            key={row.label}
            className={`flex flex-wrap items-center justify-between gap-x-3 gap-y-1 py-3 text-sm last:pb-0 ${
              i > 0 ? 'border-separator border-t' : ''
            }`}
          >
            <span className='text-foreground inline-flex min-w-0 items-center gap-1 font-medium'>
              {row.label}
              {row.tooltip && (
                <InfoTooltip
                  content={row.tooltip}
                  className='text-muted shrink-0'
                  isMultiline={row.multilineTooltip}
                />
              )}
            </span>
            <span className='ml-auto flex flex-wrap items-center justify-end gap-1 font-medium'>
              {row.value}
              {row.copyValue && <CopyButton value={row.copyValue} />}
            </span>
          </div>
        ))}
      </div>
    </section>
  )
}
