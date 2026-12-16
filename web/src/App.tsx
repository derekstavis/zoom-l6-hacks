import { Fragment, useLayoutEffect, useRef, useState, type ReactNode } from 'react'
import { zipSync } from 'fflate'
import { AlertTriangle, Download, ExternalLink, LoaderCircle, Moon, Play, Square, Sun, Upload } from 'lucide-react'
import { Alert, AlertDescription, AlertTitle } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardHeader } from '@/components/ui/card'
import { CapacityTooltip, PatchCapacity } from '@/components/patch-capacity'
import { PatchDialog } from '@/components/patch-dialog'
import { PatchCategoryIcon } from '@/components/patch-category-icon'
import { EffectOptionsDialog, PatchGuideDialog, PatchOptionsDialog, type PatchOptions } from '@/components/patch-options'
import { usePatchCapacity, type Profile } from '@/lib/capacity'
import { usePatchLink } from '@/lib/patch-links'
import { applyPatches, detectFirmwareModel, type FirmwareModel } from '@/lib/wasm'
import {
  EFFECT_REPLACEMENTS,
  LOADABLE_PATCHES,
  PATCHES,
  PATCH_GUIDES,
  effectReplacementFile,
  effectSlots,
  effectSlotName,
  mixerInfo,
  mixerModels,
  enabledFeatures,
  type EffectSlot,
  type EffectReplacementInfo,
  patchDependencies,
} from '@/lib/patches'

type Status =
  | { kind: 'idle' }
  | { kind: 'working' }
  | { kind: 'error'; message: string }

interface Selection {
  selected: Set<string>
  featureSelections: Record<string, string>
  loadFromSd: Set<string>
  effectReplacements: Record<EffectSlot, string>
}

function withSelection(previous: Set<string>, id: string, enabled: boolean) {
  const next = new Set(previous)
  if (enabled) next.add(id)
  else next.delete(id)
  return next
}

function resolveSelection({ selected, featureSelections, loadFromSd, effectReplacements }: Selection, model: FirmwareModel | null) {
  const hasEffectReplacements = Object.values(effectReplacements).some(Boolean)
  const assignedEffectPackages = EFFECT_REPLACEMENTS.filter((effect) => Object.values(effectReplacements).includes(effect.id)).map((effect) => effect.packageId)
  const firmwareRoots = [...selected].filter((id) => !loadFromSd.has(id))
  const firmwareSelections = firmwareRoots.map((id) => featureSelections[id] ?? id)
  const requiredSd = patchDependencies([...assignedEffectPackages, ...[...selected].filter((id) => loadFromSd.has(id))])
  const requiredFirmware = patchDependencies(firmwareSelections)
  const bundled = patchDependencies([...assignedEffectPackages, ...selected].map((id) => featureSelections[id] ?? id))
  const installPatchLoader = hasEffectReplacements || [...selected].some((id) => loadFromSd.has(id))
  const sdPatchesToDownload = model
    ? LOADABLE_PATCHES.filter(
        (patch) => patch.models.includes(model) && selected.has(patch.id) && loadFromSd.has(patch.id) && !bundled.has(patch.id),
      )
    : []
  const profile: Profile = {
    firmware: firmwareRoots.filter((id) => !bundled.has(id)).map((id) => featureSelections[id] ?? id),
    sd: sdPatchesToDownload.map((patch) => patch.id),
    effects: effectReplacements,
  }
  return { profile, hasEffectReplacements, requiredSd, requiredFirmware, installPatchLoader, sdPatchesToDownload }
}

function triggerDownload(bytes: Uint8Array, name: string) {
  const blob = new Blob([bytes.slice().buffer], { type: 'application/octet-stream' })
  const url = URL.createObjectURL(blob)
  const link = document.createElement('a')
  link.href = url
  link.download = name
  link.click()
  URL.revokeObjectURL(url)
}

function ModelSupportTags({ models }: { models: readonly FirmwareModel[] }) {
  return (
    <div className="flex flex-wrap items-center gap-1.5 text-sm" aria-label="Supported models">
      {mixerModels.map(({ id: model }) => {
        const supported = models.includes(model)
        return (
          <span
            key={model}
            aria-label={`${model}: ${supported ? 'supported' : 'not supported'}`}
            className={`inline-flex rounded-full border px-2 py-0.5 font-medium ${supported
              ? 'border-emerald-200 bg-emerald-50 text-emerald-800 dark:border-emerald-900 dark:bg-emerald-950/50 dark:text-emerald-300'
              : 'border-border bg-muted text-muted-foreground opacity-60'
            }`}
          >
            {model}
          </span>
        )
      })}
    </div>
  )
}

function AuthorByline({ author }: { author: string }) {
  return (
    <a
      className="text-muted-foreground relative z-10 text-sm underline underline-offset-2 hover:text-foreground"
      href={`https://github.com/${author}`}
      target="_blank"
      rel="noreferrer"
    >
      by @{author}
    </a>
  )
}

const categoryLabels: Record<string, string> = {
  all: 'All', audio: 'Audio', display: 'Display', midi: 'MIDI', effects: 'Effects', system: 'System', other: 'Other',
}

function hasPublishedDelivery(patch: { firmwareModels: readonly FirmwareModel[]; sdModels: readonly FirmwareModel[] }) {
  return patch.firmwareModels.length > 0 || patch.sdModels.length > 0
}

function galleryForModel(model: FirmwareModel | null) {
  const compatible = (item: { models: readonly FirmwareModel[] }) => model === null || item.models.includes(model)
  const patches = PATCHES.filter((patch) => compatible(patch) &&
    (model === null || !hasPublishedDelivery(patch) || patch.firmwareModels.includes(model) || patch.sdModels.includes(model)))
  const effects = EFFECT_REPLACEMENTS.filter(compatible)
  const categories = ['all', ...new Set([
    ...patches.map((patch) => patch.category),
    ...effects.map((effect) => effect.category),
  ])]
  return { patches, effects, categories }
}

function PatchPreview({ title, category, image }: { title: string; category: string; image?: string }) {
  const [playing, setPlaying] = useState(true)
  const imageClass = "patch-category-image bg-muted h-36 w-full rounded-lg border object-contain"
  if (image) {
    const src = `${import.meta.env.BASE_URL}demos/${image}`
    if (image.endsWith('.gif')) return (
      <div className="relative">
        <picture>
          {playing && <source media="(prefers-reduced-motion: no-preference)" srcSet={src} />}
          <img src={src.replace(/\.gif$/, '.png')} alt={`${title} demo`} loading="lazy"
            data-patch-category={category} className={imageClass} />
        </picture>
        <Button type="button" size="icon-sm" variant="secondary"
          className="absolute right-2 bottom-2 z-10 motion-reduce:hidden"
          aria-label={`${playing ? 'Stop' : 'Play'} ${title} demo`} onClick={() => setPlaying(!playing)}>
          {playing ? <Square aria-hidden="true" /> : <Play aria-hidden="true" />}
        </Button>
      </div>
    )
    return <img src={src} alt={`${title} demo`} loading="lazy" data-patch-category={category} className={imageClass} />
  }
  return (
    <div data-patch-category={category} className="patch-category-surface flex h-36 items-center justify-center gap-2 rounded-lg border text-base font-medium" aria-hidden="true">
      <PatchCategoryIcon category={category} className="size-6" />{categoryLabels[category] ?? category}
    </div>
  )
}

function ThemeButton() {
  const [dark, setDark] = useState(() => document.documentElement.classList.contains('dark'))
  return (
    <Button type="button" variant="outline" size="icon" aria-label={dark ? 'Use light theme' : 'Use dark theme'}
      onClick={() => {
        const next = !dark
        document.documentElement.classList.toggle('dark', next)
        try { localStorage.setItem('l6-color-theme', next ? 'dark' : 'light') } catch { /* Theme still changes for this visit. */ }
        setDark(next)
      }}>
      {dark ? <Sun aria-hidden="true" /> : <Moon aria-hidden="true" />}
    </Button>
  )
}

function GalleryCard({ title, author, version, description, models, category, image, onRemove, action }: {
  title: string
  author: string
  version: string
  description: string
  models: readonly FirmwareModel[]
  category: string
  image?: string
  onRemove?: () => void
  action: ReactNode
}) {
  return (
    <Card className="relative isolate min-w-0 gap-3 pt-3 hover:ring-foreground/25">
      <div className="px-3"><PatchPreview title={title} category={category} image={image} /></div>
      <CardHeader className="gap-1">
        <h2 className="text-lg leading-snug font-semibold">{title}</h2>
        <p className="text-muted-foreground text-sm">v{version} · <AuthorByline author={author} /></p>
      </CardHeader>
      <CardContent className="flex flex-1 flex-col gap-3">
        <p className="text-muted-foreground line-clamp-2 text-base leading-snug">{description}</p>
        <div className="mt-auto"><ModelSupportTags models={models} /></div>
        <div className="flex flex-wrap items-center justify-end gap-2 border-t pt-3">
          {onRemove && <Button type="button" size="sm" variant="destructive" className="relative z-10 mr-auto"
            aria-label={`Remove ${title}`} onClick={onRemove}>Remove</Button>}
          {action}
        </div>
      </CardContent>
    </Card>
  )
}

function EffectCredits({ effect }: { effect: EffectReplacementInfo }) {
  return (
    <div className="text-muted-foreground flex flex-wrap gap-x-4 gap-y-1 text-xs">
      {effect.basedOn && <a className="underline underline-offset-3 hover:text-foreground" href={effect.basedOn.url} target="_blank" rel="noreferrer">Based on {effect.basedOn.title}</a>}
      {effect.learnMore && <a className="underline underline-offset-3 hover:text-foreground" href={effect.learnMore.url} target="_blank" rel="noreferrer">Learn about {effect.learnMore.title}</a>}
    </div>
  )
}

function BundleSummary({ selected, effects, requiredSd, requiredFirmware }: {
  selected: Set<string>
  effects: Record<string, string>
  requiredSd: Set<string>
  requiredFirmware: Set<string>
}) {
  const patches = PATCHES.filter((patch) => selected.has(patch.id))
  const replacements = EFFECT_REPLACEMENTS.filter((effect) => Object.values(effects).includes(effect.id))
  const dependencies = [...new Set([...requiredSd, ...requiredFirmware])].filter((id) => !selected.has(id))
  return (
    <>
      <h2 className="text-lg font-semibold">Your firmware</h2>
      {patches.length + replacements.length === 0 ? (
        <p className="text-muted-foreground mt-1 text-sm">No patches selected.</p>
      ) : (
        <ul className="mt-2 flex max-h-40 flex-col gap-1.5 overflow-auto text-sm">
          {patches.map((patch) => <li className="truncate" key={patch.id} title={patch.title}>{patch.title}</li>)}
          {replacements.map((effect) => <li key={effect.id} className="truncate">
            {effect.title}{' '}
            <span className="text-muted-foreground">
              ({effectSlots.filter((slot) => effects[slot] === effect.id).map(effectSlotName).join(', ')})
            </span>
          </li>)}
        </ul>
      )}
      {dependencies.length > 0 && <p className="text-muted-foreground mt-2 truncate text-sm" title={dependencies.join(', ')}>Included automatically: {dependencies.join(', ')}</p>}
    </>
  )
}

function InstallationInstructions({ model, installPatchLoader }: {
  model: FirmwareModel | null
  installPatchLoader: boolean
}) {
  const info = model && mixerInfo(model)
  if (!info) {
    return <p className="text-muted-foreground">Choose the original firmware file to see the instructions for your mixer.</p>
  }

  const steps = [
    {
      title: 'Prepare the SD card',
      detail: <>
        {installPatchLoader && <>Remove any old <code>PATCHES</code> folder first to avoid conflicts. </>}
        Unzip the download to the root of the card, then insert it into the mixer.
      </>,
    },
    ...info.install_steps.map(({ title, detail }) => ({
      title,
      detail: detail.split(/(\*\*[^*]+\*\*)/).map((part, index) =>
        part.startsWith('**') ? <strong key={index}>{part.slice(2, -2)}</strong> : part),
    })),
  ]
  return (
    <div className="flex flex-col gap-4">
      <ol role="list" aria-label="Installation steps" className="flex flex-col gap-4">
        {steps.map(({ title, detail }, index) => (
          <li key={title} className="grid grid-cols-[auto_minmax(0,1fr)] items-start gap-3">
            <span aria-hidden="true" className="inline-grid size-8 place-items-center rounded-lg bg-teal-100 font-semibold text-teal-900 dark:bg-teal-950 dark:text-teal-200">
              {index + 1}
            </span>
            <div>
              <h3 className="font-semibold">{title}</h3>
              <p className="text-muted-foreground">{detail}</p>
            </div>
          </li>
        ))}
      </ol>
      <p className="flex items-start gap-2.5 rounded-lg border border-amber-500/30 bg-amber-500/10 px-3 py-2 text-amber-950 dark:text-amber-100">
        <AlertTriangle className="mt-1 size-4 shrink-0" aria-hidden="true" />
        Keep the mixer powered on and the SD card inserted while it updates.
      </p>
      <a className="text-muted-foreground w-fit underline underline-offset-3 hover:text-foreground" href={info.update_guide_url} target="_blank" rel="noreferrer">
        View Zoom&apos;s {model} update guide
      </a>
    </div>
  )
}

export default function App() {
  const [selected, setSelected] = useState<Set<string>>(() => new Set())
  const [featureSelections, setFeatureSelections] = useState<Record<string, string>>({})
  const [loadFromSd, setLoadFromSd] = useState<Set<string>>(
    () => new Set(LOADABLE_PATCHES.map((patch) => patch.id)),
  )
  const [effectReplacements, setEffectReplacements] = useState<Record<EffectSlot, string>>({})
  const [file, setFile] = useState<File | null>(null)
  const [model, setModel] = useState<FirmwareModel | null>(null)
  const [status, setStatus] = useState<Status>({ kind: 'idle' })
  const [category, setCategory] = useState('all')
  const patchLink = usePatchLink()
  const [installOpen, setInstallOpen] = useState(false)
  const downloadButtonRef = useRef<HTMLButtonElement>(null)
  const restoreDownloadFocus = useRef(false)
  const footerRef = useRef<HTMLElement>(null)
  const capacityRef = useRef<HTMLDivElement>(null)
  const fileInputRef = useRef<HTMLInputElement>(null)
  const fileRequest = useRef(0)
  const downloadRevision = useRef(0)
  useLayoutEffect(() => {
    const root = document.documentElement
    const footer = footerRef.current
    const dock = capacityRef.current
    if (!footer || !dock) return

    // Leave room for the fixed footer and mobile capacity card when their content wraps.
    const update = () => {
      root.style.setProperty('--site-footer-height', `${footer.offsetHeight}px`)
      root.style.setProperty('--bundle-dock-height', `${dock.offsetHeight}px`)
    }
    const observer = new ResizeObserver(update)
    observer.observe(footer)
    observer.observe(dock)
    update()
    return () => {
      observer.disconnect()
      root.style.removeProperty('--site-footer-height')
      root.style.removeProperty('--bundle-dock-height')
    }
  }, [])

  const selection = { selected, featureSelections, loadFromSd, effectReplacements }
  const recipe = resolveSelection(selection, model)
  const { profile, hasEffectReplacements, requiredSd, requiredFirmware, installPatchLoader, sdPatchesToDownload } = recipe
  const capacity = usePatchCapacity(file, model, profile, installPatchLoader)
  const canDownload = file !== null && model !== null && (selected.size > 0 || hasEffectReplacements) &&
    !capacity.blocked && status.kind !== 'working'

  const { patches: compatiblePatches, effects: compatibleEffects, categories } = galleryForModel(model)
  const requestedEffect = EFFECT_REPLACEMENTS.find((effect) => effect.id === patchLink.id || effect.packageId === patchLink.id)
  const linkedPatch = compatiblePatches.find((patch) => patch.id === patchLink.id)
  const linkedEffect = compatibleEffects.find((effect) => effect.id === requestedEffect?.id)
  const linkedGuide = requestedEffect ? requestedEffect
    : PATCH_GUIDES.find((guide) => guide.id === patchLink.id)
  const linkedCategory = linkedPatch?.category ?? linkedEffect?.category
  const activeCategory = categories.includes(category) && (!linkedCategory || linkedCategory === category) ? category : 'all'
  const followPatch = (id: string) => patchLink.setOpen(id, true)
  const visiblePatches = activeCategory === 'all' ? compatiblePatches
    : compatiblePatches.filter((patch) => patch.category === activeCategory)
  const visibleEffects = activeCategory === 'all' ? compatibleEffects : compatibleEffects.filter((effect) => effect.category === activeCategory)

  function returnToDownload(event: Event) {
    if (!restoreDownloadFocus.current) return
    restoreDownloadFocus.current = false
    event.preventDefault()
    downloadButtonRef.current?.focus()
  }

  function wouldOverflow(changes: Partial<Selection>) {
    const proposed = resolveSelection({ ...selection, ...changes }, model)
    return capacity.cannotFit(proposed.profile, proposed.installPatchLoader)
  }

  function invalidateDownload() {
    downloadRevision.current += 1
    setStatus({ kind: 'idle' })
  }

  function patchChanges(id: string, options: PatchOptions): Pick<Selection, 'selected' | 'featureSelections' | 'loadFromSd'> {
    return {
      selected: withSelection(selected, id, true),
      featureSelections: { ...featureSelections, [id]: options.selection },
      loadFromSd: withSelection(loadFromSd, id, options.fromSd),
    }
  }

  function savePatch(id: string, options: PatchOptions) {
    const changes = patchChanges(id, options)
    if (wouldOverflow(changes)) return
    setSelected(changes.selected)
    setFeatureSelections(changes.featureSelections)
    setLoadFromSd(changes.loadFromSd)
    invalidateDownload()
  }

  function removePatch(id: string) {
    setSelected((previous) => withSelection(previous, id, false))
    invalidateDownload()
  }

  async function handleFile(file: File | null) {
    const request = ++fileRequest.current
    setFile(file)
    setModel(null)
    invalidateDownload()
    if (!file) return
    try {
      const bytes = new Uint8Array(await file.arrayBuffer())
      const detected = await detectFirmwareModel(bytes)
      if (request !== fileRequest.current) return
      setModel(detected)
      const { patches, effects, categories } = galleryForModel(detected)
      const patchIds = new Set(patches.map((patch) => patch.id))
      const effectIds = new Set(effects.map((effect) => effect.id))
      const sdIds = new Set(LOADABLE_PATCHES.filter((patch) => patch.models.includes(detected)).map((patch) => patch.id))
      setCategory((previous) => categories.includes(previous) ? previous : 'all')
      setSelected((previous) => new Set([...previous].filter((id) => patchIds.has(id))))
      setLoadFromSd((previous) => new Set([
        ...[...previous].filter((id) => !patchIds.has(id) || sdIds.has(id)),
        ...patches.filter((patch) => !patch.firmwareModels.includes(detected)).map((patch) => patch.id),
      ]))
      setFeatureSelections((previous) => {
        const compatible: Record<string, string> = {}
        for (const patch of patches) {
          const value = previous[patch.id]
          if (value && enabledFeatures(value, patch.featureGroups, patch.features)
            .every((feature) => !feature.models?.length || feature.models.includes(detected))) {
            compatible[patch.id] = value
          }
        }
        return compatible
      })
      setEffectReplacements((previous) => Object.fromEntries(
        Object.entries(previous).filter(([, id]) => effectIds.has(id))))
    } catch (error) {
      if (request !== fileRequest.current) return
      setStatus({ kind: 'error', message: error instanceof Error ? error.message : String(error) })
    }
  }

  function effectChanges(id: string, slots: EffectSlot[]): Pick<Selection, 'effectReplacements'> {
    const replacements = { ...effectReplacements }
    for (const slot of effectSlots) {
      if (slots.includes(slot) && !replacements[slot]) replacements[slot] = id
      if (!slots.includes(slot) && replacements[slot] === id) replacements[slot] = ''
    }
    return { effectReplacements: replacements }
  }

  function saveEffect(id: string, slots: EffectSlot[]) {
    const changes = effectChanges(id, slots)
    if (slots.length > 0 && wouldOverflow(changes)) return
    setEffectReplacements(changes.effectReplacements)
    invalidateDownload()
  }

  async function downloadBundle() {
    if (!file || !model || !canDownload) return
    const revision = ++downloadRevision.current
    setStatus({ kind: 'working' })
    try {
      const bytes = new Uint8Array(await file.arrayBuffer())
      const outcome = await applyPatches(bytes, profile.firmware, installPatchLoader)
      const entries = await Promise.all(
        sdPatchesToDownload.map(async (patch) => {
          const response = await fetch(
            `${import.meta.env.BASE_URL}loadable-patches/${model}/${patch.fileName}`,
          )
          if (!response.ok) throw new Error(`Couldn't load ${patch.title}.`)
          const prefix = String(patch.order).padStart(2, '0')
          return [`PATCHES/${prefix}-${patch.fileName}`, new Uint8Array(await response.arrayBuffer())] as const
        }),
      )
      if (hasEffectReplacements) {
        const { file, order } = await effectReplacementFile(import.meta.env.BASE_URL, effectReplacements)
        const response = await fetch(`${import.meta.env.BASE_URL}loadable-patches/${file}`)
        if (!response.ok) throw new Error("Couldn't load the selected effect replacements.")
        const fileName = file.split('/').pop()
        const prefix = String(order).padStart(2, '0')
        entries.push([`PATCHES/${prefix}-${fileName}`, new Uint8Array(await response.arrayBuffer())])
      }
      const files: Record<string, Uint8Array> = Object.fromEntries(entries)
      files[`${model}.BIN`] = outcome.package
      if (revision !== downloadRevision.current) return
      const archive = zipSync(files, { level: 0 })
      triggerDownload(archive, `${model}-firmware-update.zip`)
      setStatus({ kind: 'idle' })
      restoreDownloadFocus.current = true
      setInstallOpen(true)
    } catch (error) {
      if (revision === downloadRevision.current) setStatus({
        kind: 'error',
        message: error instanceof Error ? error.message : String(error),
      })
    }
  }

  return (
    <div className="patch-page mx-auto flex min-h-svh max-w-[1440px] flex-col gap-5 px-3 pt-5 sm:px-6 sm:pt-7">
      <header className="patch-masthead flex items-start gap-2.5 rounded-xl border px-3 py-3 sm:items-center sm:gap-4 sm:px-4">
        <img className="size-9 shrink-0 sm:size-12" src={`${import.meta.env.BASE_URL}favicon.svg`} alt="" width={48} height={48} />
        <div className="min-w-0 flex-1">
          <h1 className="text-xl leading-tight font-semibold tracking-tight sm:text-3xl">
            Zoom L6 &amp; L6max Firmware Mods
          </h1>
          <p className="text-muted-foreground mt-0.5 text-base leading-snug">
            Community-built mods to improve your mixer.
          </p>
        </div>
        <div className="patch-masthead-meter hidden shrink-0 min-[960px]:grid" aria-hidden="true">
          <span className="meter-segments" />
          <span className="meter-segments" />
        </div>
        <div className="shrink-0"><ThemeButton /></div>
      </header>

      {patchLink.id !== null && !linkedGuide && (
        <Alert>
          <AlertTriangle />
          <AlertTitle>Patch not found</AlertTitle>
          <AlertDescription>This link doesn’t match a patch in the gallery.</AlertDescription>
        </Alert>
      )}

      {linkedGuide && !linkedCategory && (
        <PatchGuideDialog key={linkedGuide.id} item={linkedGuide}
          metadata={requestedEffect && <EffectCredits effect={requestedEffect} />}
          unavailableFor={model && !linkedGuide.models.includes(model) ? model : undefined}
          session={patchLink.session}
          onOpenChange={() => { if (patchLink.id !== null) patchLink.setOpen(patchLink.id, false) }}
          onFollowPatch={followPatch}
        />
      )}

      <div className="grid grid-cols-[minmax(0,1fr)] items-start gap-5 min-[960px]:grid-cols-[minmax(0,1fr)_clamp(20.5rem,26vw,23rem)] min-[960px]:gap-x-7 min-[960px]:gap-y-4">
        <aside className="flex flex-col gap-3 min-[960px]:sticky min-[960px]:top-4 min-[960px]:col-start-2 min-[960px]:row-start-2" aria-label="Firmware and bundle">
          <Card size="sm">
            <CardContent className="flex flex-col gap-3">
              <div className="flex flex-col gap-1">
                <h2 className="text-lg font-semibold">Original firmware</h2>
                <p className="text-muted-foreground text-base">Download the stock update from Zoom.</p>
                <div className="text-muted-foreground flex items-center gap-2 text-sm whitespace-nowrap">
                  {mixerModels.map(({ id, support_url }, index) => (
                    <Fragment key={id}>
                      {index > 0 && <span aria-hidden="true">·</span>}
                      <a className="underline underline-offset-3 hover:text-foreground" href={support_url} target="_blank" rel="noreferrer">{id} support</a>
                    </Fragment>
                  ))}
                </div>
              </div>
              <input ref={fileInputRef} type="file" accept=".bin" aria-label="Original firmware file" className="hidden"
                onChange={(event) => { void handleFile(event.target.files?.[0] ?? null) }} />
              <div
                className="flex min-w-0 items-center justify-between gap-1.5 rounded-lg border border-dashed px-1.5 py-2 sm:gap-2 sm:px-2"
                onDragOver={(event) => { event.preventDefault(); event.dataTransfer.dropEffect = 'copy' }}
                onDrop={(event) => {
                  event.preventDefault()
                  const dropped = event.dataTransfer.files[0]
                  if (dropped) void handleFile(dropped)
                }}
              >
                <div className="min-w-0 flex-1 text-sm whitespace-nowrap max-[359px]:text-[0.8125rem]" aria-live="polite">
                  {file ? (
                    <>
                      <span className="block truncate font-medium" title={file.name}>{file.name}</span>
                      <span className="text-muted-foreground">{model ? `${model} · ` : ''}{(file.size / 1024).toFixed(0)} KiB</span>
                    </>
                  ) : <span className="text-muted-foreground block">Drop the original .bin here</span>}
                </div>
                <Button type="button" size="sm" variant="outline" className="max-[359px]:px-2" onClick={() => fileInputRef.current?.click()}>
                  <Upload aria-hidden="true" className="hidden min-[350px]:block" />
                  {file ? 'Change file' : 'Choose file'}
                </Button>
              </div>
              {!model && status.kind === 'error' && (
                <Alert variant="destructive">
                  <AlertTriangle />
                  <AlertTitle>Couldn't read the firmware</AlertTitle>
                  <AlertDescription>{status.message}</AlertDescription>
                </Alert>
              )}
            </CardContent>
          </Card>
          <PatchCapacity
            ram={capacity.ram}
            stockRam={capacity.stockRam}
            rom={capacity.rom}
            stockRom={capacity.stockRom}
            dockRef={capacityRef}
            error={model && status.kind === 'error' ? status.message : undefined}
            summary={<BundleSummary selected={selected} effects={effectReplacements} requiredSd={requiredSd} requiredFirmware={requiredFirmware} />}
            action={<CapacityTooltip blocked={capacity.blocked}>
              <Button ref={downloadButtonRef} type="button" size="lg" disabled={!canDownload} onClick={() => void downloadBundle()}
                className="max-sm:size-11 max-sm:px-0 min-[960px]:w-full">
                {status.kind === 'working'
                  ? <LoaderCircle aria-hidden="true" className="size-5 motion-safe:animate-spin" />
                  : <Download aria-hidden="true" className="size-5" />}
                <span className="sr-only sm:not-sr-only">{status.kind === 'working' ? 'Preparing…' : 'Download'}</span>
              </Button>
            </CapacityTooltip>}
          />
          <PatchDialog
            title={model ? `Install on your ${model}` : 'Install on your mixer'}
            description={installPatchLoader ? 'Firmware update and SD card patches' : 'Firmware update'}
            open={installOpen}
            onOpenChange={setInstallOpen}
            onCloseAutoFocus={returnToDownload}
          >
            <InstallationInstructions model={model} installPatchLoader={installPatchLoader} />
          </PatchDialog>
        </aside>

        <div role="group" aria-label="Patch categories" className="flex flex-wrap gap-1.5 min-[960px]:col-span-2 min-[960px]:row-start-1">
          {categories.map((value) => (
            <Button key={value} type="button" size="default" variant={activeCategory === value ? 'default' : 'outline'}
              aria-pressed={activeCategory === value} data-patch-category={value === 'all' ? undefined : value}
              className={`rounded-full pointer-coarse:min-h-11 ${value === 'all' ? '' : 'patch-category-filter'}`} onClick={() => setCategory(value)}>
              {categoryLabels[value] ?? value}
            </Button>
          ))}
        </div>

        <main aria-label="Patch gallery" className="patch-gallery flex min-w-0 flex-col gap-4 min-[960px]:col-start-1 min-[960px]:row-start-2">
          {visiblePatches.length === 0 && visibleEffects.length === 0 && (
            <p className="text-muted-foreground text-base" role="status">No patches available.</p>
          )}
          <div className="patch-gallery-grid">
            {visiblePatches.map((patch) => {
              const required = requiredSd.has(patch.id) || requiredFirmware.has(patch.id)
              const added = selected.has(patch.id)
              const sdAvailable = model ? patch.sdModels.includes(model) : patch.sdModels.length > 0
              const firmwareAvailable = model ? patch.firmwareModels.includes(model) : patch.firmwareModels.length > 0
              const fromSd = requiredSd.has(patch.id) ||
                (!required && sdAvailable && (!firmwareAvailable || loadFromSd.has(patch.id)))
              const current = featureSelections[patch.id] ?? patch.id
              return (
                <GalleryCard key={patch.id} title={patch.title} author={patch.author} version={patch.version}
                  description={patch.summary} models={patch.models} category={patch.category} image={patch.demoImage}
                  onRemove={added && !required ? () => removePatch(patch.id) : undefined}
                  action={sdAvailable || firmwareAvailable ? <PatchOptionsDialog
                    key={model ?? 'browse'} patch={patch} model={model} added={added} required={required}
                    sdAvailable={sdAvailable} firmwareAvailable={firmwareAvailable} initial={{ selection: current, fromSd }}
                    session={patchLink.id === patch.id ? patchLink.session : null}
                    onOpenChange={(open) => patchLink.setOpen(patch.id, open)}
                    onFollowPatch={followPatch}
                    blocked={(options) => wouldOverflow(patchChanges(patch.id, options))}
                    onSave={(options) => savePatch(patch.id, options)}
                    onRemove={() => removePatch(patch.id)}
                  /> : <PatchGuideDialog item={patch}
                    trigger={<Button type="button" size="sm" variant="outline"
                      className="after:absolute after:inset-0 after:rounded-xl focus-visible:after:ring-2 focus-visible:after:ring-ring"
                      aria-label={`View ${patch.title} details`}>Details</Button>}
                    session={patchLink.id === patch.id ? patchLink.session : null}
                    onOpenChange={(open) => patchLink.setOpen(patch.id, open)}
                    onFollowPatch={followPatch}
                  />}
                />
              )
            })}
            {visibleEffects.map((effect) => {
              const assigned = effectSlots.filter((slot) => effectReplacements[slot] === effect.id)
              return (
                <GalleryCard key={effect.id} title={effect.title} author={effect.author} version={effect.version}
                  description={effect.description} models={effect.models} category={effect.category}
                  onRemove={assigned.length > 0 ? () => saveEffect(effect.id, []) : undefined}
                  action={<EffectOptionsDialog key={model ?? 'browse'} effect={effect} current={assigned}
                    metadata={<EffectCredits effect={effect} />}
                    session={linkedEffect?.id === effect.id ? patchLink.session : null}
                    onOpenChange={(open) => patchLink.setOpen(!open && patchLink.id !== null ? patchLink.id : effect.id, open)}
                    onFollowPatch={followPatch}
                    ownedBy={(slot) => EFFECT_REPLACEMENTS.find((item) => item.id !== effect.id && item.id === effectReplacements[slot])?.title}
                    blocked={(slots) => wouldOverflow(effectChanges(effect.id, slots))}
                    onSave={(slots) => saveEffect(effect.id, slots)}
                    onRemove={() => saveEffect(effect.id, [])}
                  />}
                />
              )
            })}
          </div>
        </main>
      </div>

      <footer ref={footerRef} className="bg-background text-muted-foreground fixed inset-x-0 bottom-0 z-20 border-t px-3 pt-2 pb-[calc(0.5rem+env(safe-area-inset-bottom))] text-center text-[0.8125rem]">
        Not affiliated with or endorsed by Zoom Corporation. Experimental,
        independently developed firmware patches — use at your own risk.{' '}
        <a className="ml-1 inline-flex items-center gap-1 underline underline-offset-3 hover:text-foreground"
          href="https://github.com/derekstavis/zoom-l6-hacks" target="_blank" rel="noreferrer">
          About this project <ExternalLink className="size-3" aria-hidden="true" />
        </a>
      </footer>
    </div>
  )
}
