import { AudioLines, Monitor, Plug, SlidersHorizontal, Wrench } from 'lucide-react'

export const patchCategoryIcons = {
  audio: AudioLines,
  display: Monitor,
  midi: Plug,
  effects: SlidersHorizontal,
  other: Wrench,
} as const
