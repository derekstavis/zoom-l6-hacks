import { AudioLines, Monitor, Plug, SlidersHorizontal, Wrench } from 'lucide-react'

const icons = {
  audio: AudioLines,
  display: Monitor,
  midi: Plug,
  effects: SlidersHorizontal,
} as const

export function PatchCategoryIcon({ category, className }: { category: string; className?: string }) {
  const Icon = icons[category as keyof typeof icons] ?? Wrench
  return <Icon aria-hidden="true" className={className} />
}

export function PatchCategoryMark({ category }: { category: string }) {
  return (
    <span data-patch-category={category} className="patch-category-surface inline-flex size-12 shrink-0 items-center justify-center rounded-lg border sm:size-14">
      <PatchCategoryIcon category={category} className="size-5 sm:size-6" />
    </span>
  )
}
