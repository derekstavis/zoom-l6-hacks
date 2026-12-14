import { useEffect, useRef, useState } from 'react'
import { patchIdFromUrl, patchPath } from './patch-paths'

const entryKey = 'l6PatchDialog'

function readPatchId() {
  return patchIdFromUrl(new URL(window.location.href))
}

export function patchUrl(id: string) {
  const url = new URL(window.location.href)
  url.pathname = patchPath(id)
  url.searchParams.delete('patch')
  return url
}

export function restorePatchLinkFocus(event: Event) {
  // The previous dialog must not return focus to its card while another patch is opening.
  if (readPatchId() !== null) event.preventDefault()
}

export function usePatchLink() {
  const [link, setLink] = useState(() => ({ id: readPatchId(), session: 0 }))
  const closing = useRef(false)

  useEffect(() => {
    function onPopState() {
      const id = readPatchId()
      closing.current = false
      setLink((previous) => ({ id, session: previous.session + 1 }))
    }

    window.addEventListener('popstate', onPopState)
    return () => window.removeEventListener('popstate', onPopState)
  }, [])

  function setOpen(id: string, open: boolean) {
    const current = readPatchId()
    if (open) {
      if (current === id) return
      window.history.pushState({ ...window.history.state, [entryKey]: current === null ? id : null }, '', patchUrl(id))
      setLink((previous) => ({ id, session: previous.session + 1 }))
    } else if (current === id && !closing.current) {
      // Go back to the gallery only if this entry was opened from it. A related link may have another dialog behind it.
      if (window.history.state?.[entryKey] === id) {
        closing.current = true
        window.history.back()
      } else {
        const url = new URL(window.location.href)
        url.pathname = '/'
        url.searchParams.delete('patch')
        window.history.replaceState(window.history.state, '', url)
        setLink((previous) => ({ id: null, session: previous.session + 1 }))
      }
    }
  }

  return { ...link, setOpen }
}
