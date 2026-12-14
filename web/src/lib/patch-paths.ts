export function patchPath(id: string) {
  return `/patch/${encodeURIComponent(id)}/`
}

export function patchIdFromUrl(url: URL) {
  const slug = /^\/patch\/([^/]+)\/?$/.exec(url.pathname)?.[1]
  if (slug !== undefined) {
    try {
      return decodeURIComponent(slug)
    } catch {
      return null
    }
  }
  return url.searchParams.get('patch')
}
