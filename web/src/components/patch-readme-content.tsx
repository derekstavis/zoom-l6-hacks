import { useEffect, useState } from 'react'
import Markdown, { defaultUrlTransform } from 'react-markdown'
import remarkGfm from 'remark-gfm'
import { PatchLink } from '@/components/patch-link'
import { patchIdForReadmeLink } from '@/lib/patches'

const readmes = import.meta.glob<string>('../../../patches/*/*.md', { query: '?raw', import: 'default' })

export default function ReadmeContent({ path, url, onFollowPatch }: { path: string; url: string; onFollowPatch: (id: string) => void }) {
  const [text, setText] = useState<string | null>()
  useEffect(() => {
    let active = true
    const read = readmes[`../../../${path}`]
    if (read) {
      void read().then(
        (value) => {
          // The dialog already has the patch title. Keep the development footer in the repository only.
          if (active) setText(value.replace(/^# [^\n]+\n+/, '').replace(/\n+\[Development notes[^\]\n]*\]\((?:\.\/)?docs\/development\.md(?:#[^)\n]*)?\)\s*$/, ''))
        },
        () => { if (active) setText(null) },
      )
    }
    return () => { active = false }
  }, [path])

  if (text === null || !readmes[`../../../${path}`]) return <p className="text-muted-foreground text-sm">README unavailable.</p>
  if (text === undefined) return <p className="text-muted-foreground text-sm" role="status">Loading README…</p>

  return (
    <div className="patch-readme text-base leading-relaxed">
      <Markdown remarkPlugins={[remarkGfm]} urlTransform={(value, key) => {
        const allowed = defaultUrlTransform(value)
        if (!allowed) return ''
        const resolved = new URL(allowed, url)
        if (key === 'src' && resolved.hostname === 'github.com') {
          return `https://raw.githubusercontent.com${resolved.pathname.replace('/blob/', '/')}`
        }
        return resolved.href
      }} components={{
        a: ({ node: _node, href, ...props }) => {
          const id = href && patchIdForReadmeLink(href)
          return id
            ? <PatchLink {...props} patchId={id} onFollowPatch={onFollowPatch} />
            : <a {...props} href={href} target="_blank" rel="noreferrer" />
        },
        table: ({ node: _node, ...props }) => <div className="patch-readme-table"><table {...props} /></div>,
      }}>
        {text}
      </Markdown>
    </div>
  )
}
