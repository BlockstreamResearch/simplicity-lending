import InfoTooltip from '@/components/InfoTooltip'
import type { ConfigAsset } from '@/constants/network-config'

interface AmountHeroCardProps {
  label: string
  tooltip?: string
  caption?: string | null
  icon: ConfigAsset['icon']
  value: string
  unit: string
}

export default function AmountHeroCard({
  label,
  tooltip,
  caption,
  icon: Icon,
  value,
  unit,
}: AmountHeroCardProps) {
  return (
    <section className='bg-surface-secondary flex flex-col gap-3 rounded-xl p-6'>
      <span className='text-h4 text-muted inline-flex items-center gap-1.5'>
        {label}
        {tooltip && <InfoTooltip content={tooltip} className='shrink-0' iconClassName='size-4' />}
      </span>
      <div className='flex flex-col gap-1.5'>
        <p className='flex items-center gap-2'>
          <Icon className='size-6 shrink-0' />
          <span className='flex min-w-0 flex-wrap items-baseline gap-x-2'>
            <span className='text-h2 sm:text-display break-all'>{value}</span>
            <span className='text-muted text-sm font-medium whitespace-nowrap'>{unit}</span>
          </span>
        </p>
        {caption && <span className='text-muted text-xs'>{caption}</span>}
      </div>
    </section>
  )
}
