import { lazy, Suspense, type ReactNode } from 'react'

const ReadmeContent = lazy(() => import('@/components/patch-readme-content'))

export function PatchReadme({ path, url, metadata, onFollowPatch }: { path: string; url: string; metadata?: ReactNode; onFollowPatch: (id: string) => void }) {
  return (
    <div className="flex flex-col gap-3">
      {metadata}
      <Suspense fallback={<p className="text-muted-foreground text-sm" role="status">Loading README…</p>}>
        <ReadmeContent path={path} url={url} onFollowPatch={onFollowPatch} />
      </Suspense>
    </div>
  )
}
