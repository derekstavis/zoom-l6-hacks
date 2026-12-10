import type { ReactNode } from 'react'
import { X } from 'lucide-react'
import { Dialog } from 'radix-ui'
import { Button } from '@/components/ui/button'

export function PatchDialog({ title, description, titleAdornment, children, guide, actions, headerMetadata, headerAction, trigger, open, onOpenChange, onCloseAutoFocus }: {
  title: string
  description: string
  titleAdornment?: ReactNode
  children: ReactNode
  guide?: ReactNode
  actions?: ReactNode
  headerMetadata?: ReactNode
  headerAction?: ReactNode
  trigger?: ReactNode
  open?: boolean
  onOpenChange?: (open: boolean) => void
  onCloseAutoFocus?: (event: Event) => void
}) {
  const split = guide != null
  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      {trigger && <Dialog.Trigger asChild>{trigger}</Dialog.Trigger>}
      <Dialog.Portal>
        <Dialog.Overlay className="fixed inset-0 z-40 bg-black/55" />
        <Dialog.Content onCloseAutoFocus={onCloseAutoFocus} className={`bg-background text-foreground fixed inset-x-4 top-1/2 z-50 mx-auto flex max-h-[min(85dvh,52rem)] text-base leading-relaxed -translate-y-1/2 flex-col overflow-hidden rounded-xl border shadow-xl ${split ? 'h-[min(85dvh,44rem)] max-w-[72rem] min-[800px]:grid min-[800px]:grid-cols-[minmax(0,3fr)_minmax(0,2fr)] min-[800px]:grid-rows-[auto_minmax(0,1fr)_auto]' : 'max-w-2xl'} ${split ? 'max-sm:inset-x-0 max-sm:top-0 max-sm:h-dvh max-sm:max-h-none max-sm:translate-y-0 max-sm:rounded-none max-sm:border-0 max-sm:shadow-none' : ''}`}>
          <header className={`col-span-2 flex shrink-0 items-center justify-between gap-2 border-b sm:gap-4 px-4 py-3 sm:px-5 ${split ? 'max-sm:pt-[max(0.75rem,env(safe-area-inset-top))]' : ''}`}>
            <div className="flex min-w-0 items-center gap-2 sm:gap-3">
              {titleAdornment}
              <div className="min-w-0">
                <Dialog.Title className="text-xl leading-snug font-semibold">{title}</Dialog.Title>
                {headerMetadata ? (
                  <div className="mt-1 flex min-w-0 items-baseline gap-2">
                    {headerMetadata}
                    <span className="text-muted-foreground hidden sm:inline" aria-hidden="true">·</span>
                    <Dialog.Description className="text-muted-foreground sr-only sm:not-sr-only sm:min-w-0 sm:truncate sm:text-sm" title={description}>
                      {description}
                    </Dialog.Description>
                  </div>
                ) : <Dialog.Description className="text-muted-foreground mt-1">{description}</Dialog.Description>}
              </div>
            </div>
            <div className="flex shrink-0 items-center gap-1">
              {headerAction}
              <Dialog.Close asChild>
                <Button type="button" variant="ghost" size="icon" aria-label="Close"><X aria-hidden="true" /></Button>
              </Dialog.Close>
            </div>
          </header>
          {split ? (
            <div className="min-h-0 flex-1 overflow-auto overscroll-contain min-[800px]:contents">
              <section aria-label="Options" className="min-w-0 px-4 py-5 sm:px-6 min-[800px]:max-[880px]:px-4 min-[800px]:col-start-2 min-[800px]:row-start-2 min-[800px]:overflow-auto min-[800px]:overscroll-contain min-[800px]:border-l">
                {children}
              </section>
              <section aria-label="How to use" className="min-w-0 border-t px-4 py-5 sm:px-6 min-[800px]:col-start-1 min-[800px]:row-span-2 min-[800px]:row-start-2 min-[800px]:overflow-auto min-[800px]:overscroll-contain min-[800px]:border-t-0">
                {guide}
              </section>
            </div>
          ) : (
            <div className={`min-h-0 flex-1 overflow-auto overscroll-contain px-4 py-4 sm:px-5 ${split ? 'max-sm:pb-[max(1rem,env(safe-area-inset-bottom))]' : ''}`}>
              {children}
            </div>
          )}
          {actions && <footer className={`col-start-2 row-start-3 shrink-0 border-t px-4 py-3 sm:px-5 min-[800px]:border-l ${split ? 'max-sm:pb-[max(0.75rem,env(safe-area-inset-bottom))]' : ''}`}>{actions}</footer>}
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  )
}
