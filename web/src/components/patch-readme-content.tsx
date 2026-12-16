import { useEffect, useState } from 'react'
import Markdown, { defaultUrlTransform } from 'react-markdown'
import remarkGfm from 'remark-gfm'
import { PatchLink } from '@/components/patch-link'
import { patchIdForReadmeLink } from '@/lib/patches'

const readmes = import.meta.glob<string>('../../../patches/*/*.md', { query: '?raw', import: 'default' })
const illustrations = import.meta.glob<string>('../../../patches/*/docs/images/*.{png,svg,webp,jpg,jpeg,gif}', {
  eager: true, query: '?url', import: 'default',
})

const assetOrigin = 'https://readme-assets.invalid'

function bundledIllustration(value: string, readmePath: string) {
  const asset = new URL(value, new URL(readmePath, assetOrigin))
  if (asset.origin === assetOrigin) return illustrations[`../../..${asset.pathname}`]
}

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

  if (text === null || !readmes[`../../../${path}`]) return <p className="text-muted-foreground">README unavailable.</p>
  if (text === undefined) return <p className="text-muted-foreground" role="status">Loading README…</p>

  return (
    <div className="patch-readme">
      <Markdown remarkPlugins={[remarkGfm]} urlTransform={(value, key) => {
        const allowed = defaultUrlTransform(value)
        if (!allowed) return ''
        const resolved = new URL(allowed, url)
        if (key === 'src') {
          const bundled = bundledIllustration(allowed, path)
          if (bundled) return bundled
          if (resolved.hostname === 'github.com') {
            return `https://raw.githubusercontent.com${resolved.pathname.replace('/blob/', '/')}`
          }
        }
        return resolved.href
      }} components={{
        a: ({ node: _node, href, ...props }) => {
          const id = href && patchIdForReadmeLink(href)
          return id
            ? <PatchLink {...props} patchId={id} onFollowPatch={onFollowPatch} />
            : <a {...props} href={href} target="_blank" rel="noreferrer" />
        },
        p: ({ node, children, ...props }) => {
          const content = node?.children.filter((child) => child.type !== 'text' || child.value.trim() !== '')
          const images = content?.flatMap((child) => child.type === 'element' && child.tagName === 'img' ? [child] : [])
          if (!images?.length || images.length !== content?.length) {
            return <p {...props}>{children}</p>
          }
          return (
            <div className="patch-readme-figures">
              {images.map(({ properties }, index) => {
                const src = typeof properties.src === 'string' ? properties.src : undefined
                const alt = typeof properties.alt === 'string' ? properties.alt : ''
                const diagram = src?.endsWith('.svg') || src?.startsWith('data:image/svg+xml')
                return (
                  <figure key={index} className={diagram ? 'patch-readme-diagram' : undefined}>
                    <img src={src} alt={alt} decoding="async" />
                    {alt && !diagram && <figcaption aria-hidden="true">{alt}</figcaption>}
                  </figure>
                )
              })}
            </div>
          )
        },
        table: ({ node: _node, ...props }) => <div className="patch-readme-table"><table {...props} /></div>,
      }}>
        {text}
      </Markdown>
    </div>
  )
}
