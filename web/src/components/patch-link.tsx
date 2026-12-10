import type { ComponentProps } from 'react'
import { patchUrl } from '@/lib/patch-links'

export function PatchLink({ patchId, onFollowPatch, ...props }: Omit<ComponentProps<'a'>, 'href' | 'onClick'> & {
  patchId: string
  onFollowPatch: (id: string) => void
}) {
  return <a {...props} href={patchUrl(patchId).href} onClick={(event) => {
    if (event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return
    event.preventDefault()
    onFollowPatch(patchId)
  }} />
}
