import { useState, type ReactNode, type Ref } from 'react'
import { Tooltip } from 'radix-ui'
import { Card, CardContent } from '@/components/ui/card'

const noSpace = "Can’t fit patch on available memory"

export function CapacityTooltip({ children, blocked, focusable = true }: { children: ReactNode; blocked: boolean; focusable?: boolean }) {
  const [open, setOpen] = useState(false)
  if (!blocked) return children
  return (
    <Tooltip.Provider delayDuration={120}>
      <Tooltip.Root open={open} onOpenChange={setOpen}>
        <Tooltip.Trigger asChild>
          <span className={`cursor-not-allowed [&_:disabled]:pointer-events-none ${focusable ? 'inline-flex' : 'block'}`}
            tabIndex={focusable ? 0 : undefined}
            onFocus={() => setOpen(true)}
            onClick={(event) => { event.preventDefault(); setOpen(true) }}
            aria-label={focusable ? noSpace : undefined}>
            {children}
          </span>
        </Tooltip.Trigger>
        <Tooltip.Portal>
          <Tooltip.Content side="top" sideOffset={6}
            className="bg-primary text-primary-foreground z-60 max-w-56 rounded-md px-3 py-1.5 text-xs shadow-md">
            {noSpace}
            <Tooltip.Arrow className="fill-primary" />
          </Tooltip.Content>
        </Tooltip.Portal>
      </Tooltip.Root>
    </Tooltip.Provider>
  )
}

function CapacityBar({ label, available, baseline, tone }: { label: string; available?: number; baseline?: number; tone: 'ram' | 'rom' }) {
  const known = available !== undefined && baseline !== undefined && baseline > 0
  const percent = known ? Math.max(0, Math.min(100, 100 * available / baseline)) : 0
  const amount = available === undefined ? '—' : `${(Math.max(0, available) / 1024).toLocaleString(undefined, { maximumFractionDigits: 1 })} KiB`
  return (
    <div className="flex min-w-0 flex-col gap-1 text-[0.8125rem] sm:text-sm">
      <span className="font-medium">{label}</span>
      <div className="bg-muted h-2 overflow-hidden rounded-full"
        {...(known ? { role: 'progressbar', 'aria-label': label, 'aria-valuenow': Math.round(percent), 'aria-valuetext': `${amount} available` } : { 'aria-hidden': true })}>
        <div className={`h-full rounded-full transition-[width] motion-reduce:transition-none ${tone === 'ram' ? 'bg-teal-600 dark:bg-teal-400' : 'bg-violet-600 dark:bg-violet-400'}`} style={{ width: `${percent}%` }} />
      </div>
      <span aria-live="polite" className="text-muted-foreground tabular-nums">{amount}</span>
    </div>
  )
}

export function PatchCapacity({ ram, stockRam, rom, stockRom, action, error, summary, dockRef }: {
  ram?: number; stockRam?: number; rom?: number; stockRom?: number; action: ReactNode; error?: string;
  summary: ReactNode; dockRef: Ref<HTMLDivElement>;
}) {
  return (
    <div ref={dockRef} aria-label="Patch capacity and download" role="region" className="patch-capacity-dock pointer-events-none fixed inset-x-0 z-30 min-[960px]:pointer-events-auto min-[960px]:static">
      <Card className="pointer-events-auto mx-auto w-full max-w-2xl gap-0 shadow-lg min-[960px]:shadow-none" size="sm">
        <CardContent className="flex flex-col gap-2.5">
          <div className="hidden min-[960px]:block">{summary}</div>
          {error && <p className="text-destructive max-h-16 overflow-auto text-xs" role="alert">{error}</p>}
          <div className="flex items-center gap-2 sm:gap-4 min-[960px]:flex-col min-[960px]:items-stretch">
            <div className="grid min-w-0 flex-1 grid-cols-2 gap-3 sm:gap-4">
              <CapacityBar tone="ram" label="Available RAM" available={ram} baseline={stockRam} />
              <CapacityBar tone="rom" label="Available ROM" available={rom} baseline={stockRom} />
            </div>
            {action}
          </div>
        </CardContent>
      </Card>
    </div>
  )
}
