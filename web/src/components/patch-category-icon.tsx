import { patchCategoryIcons } from '@/lib/patch-category-icons'

export function PatchCategoryIcon({ category, className }: { category: string; className?: string }) {
  const Icon = patchCategoryIcons[category as keyof typeof patchCategoryIcons] ?? patchCategoryIcons.other
  return <Icon aria-hidden="true" className={className} />
}

export function PatchCategoryMark({ category }: { category: string }) {
  return (
    <span data-patch-category={category} className="patch-category-surface inline-flex size-12 shrink-0 items-center justify-center rounded-lg border sm:size-14">
      <PatchCategoryIcon category={category} className="size-5 sm:size-6" />
    </span>
  )
}
