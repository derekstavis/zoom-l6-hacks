import { useRef, useState } from 'react'
import { zipSync } from 'fflate'
import { AlertTriangle, Check, ChevronDown, Download, ExternalLink, Info, Upload } from 'lucide-react'
import { DropdownMenu, Tooltip } from 'radix-ui'
import { Alert, AlertDescription, AlertTitle } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardHeader } from '@/components/ui/card'
import { CapacityTooltip, PatchCapacity } from '@/components/patch-capacity'
import { Label } from '@/components/ui/label'
import { Switch } from '@/components/ui/switch'
import { usePatchCapacity, type Profile } from '@/lib/capacity'
import { applyPatches, choosePatchFeature, detectFirmwareModel, type FirmwareModel } from '@/lib/wasm'
import {
  EFFECT_REPLACEMENTS,
  LOADABLE_PATCHES,
  PATCHES,
  effectReplacementFile,
  enabledFeatures,
  type PatchInfo,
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
  effectReplacements: Record<string, string>
  enabledEffects: Set<string>
}

function withSelection(previous: Set<string>, id: string, enabled: boolean) {
  const next = new Set(previous)
  if (enabled) next.add(id)
  else next.delete(id)
  return next
}

function resolveSelection({ selected, featureSelections, loadFromSd, effectReplacements, enabledEffects }: Selection, model: FirmwareModel | null) {
  const hasEffectReplacements = Object.values(effectReplacements).some(Boolean)
  const enabledEffectPackages = EFFECT_REPLACEMENTS.filter((effect) => enabledEffects.has(effect.id)).map((effect) => effect.packageId)
  const assignedEffectPackages = EFFECT_REPLACEMENTS.filter((effect) => Object.values(effectReplacements).includes(effect.id)).map((effect) => effect.packageId)
  const firmwareRoots = [...selected].filter((id) => !loadFromSd.has(id))
  const firmwareSelections = firmwareRoots.map((id) => featureSelections[id] ?? id)
  const requiredSd = patchDependencies([...enabledEffectPackages, ...[...selected].filter((id) => loadFromSd.has(id))])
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

/** Predict the canonical token for an option before the WASM action validates it. */
function candidateFeature(patch: PatchInfo, selection: string, feature: PatchInfo['features'][number]) {
  const defaults = new Set(patch.featureGroups.map((group) => group.default))
  const enabled = new Set(enabledFeatures(selection, patch.featureGroups, patch.features).map((item) => item.id))
  enabled.add(feature.id)
  return [patch.id, ...patch.features
    .filter((item) => enabled.has(item.id) && !defaults.has(item.id) &&
      (!feature.group || item.group !== feature.group || item.id === feature.id))
    .map((item) => item.id)].join('+')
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
    <div className="mt-1 flex flex-wrap items-center gap-1.5 text-xs" aria-label="Supported models">
      <span className="text-muted-foreground">Works on</span>
      {(['L6', 'L6max'] as const).map((model) => {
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
      className="text-muted-foreground text-xs underline underline-offset-2 hover:text-foreground"
      href={`https://github.com/${author}`}
      target="_blank"
      rel="noreferrer"
    >
      by @{author}
    </a>
  )
}

function InstallMethodInfo({ message }: { message: string }) {
  return (
    <Tooltip.Provider delayDuration={250}>
      <Tooltip.Root>
        <Tooltip.Trigger asChild>
          <button
            type="button"
            aria-label="Installation method information"
            className="text-muted-foreground inline-flex size-4 items-center justify-center rounded-full hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring"
          >
            <Info aria-hidden="true" className="size-3.5" />
          </button>
        </Tooltip.Trigger>
        <Tooltip.Portal>
          <Tooltip.Content
            side="top"
            sideOffset={6}
            className="bg-primary text-primary-foreground z-50 max-w-56 rounded-md px-3 py-1.5 text-xs shadow-md"
          >
            {message}
            <Tooltip.Arrow className="fill-primary" />
          </Tooltip.Content>
        </Tooltip.Portal>
      </Tooltip.Root>
    </Tooltip.Provider>
  )
}

function InstallationMethodLabel({ info }: { info?: string }) {
  return (
    <span className="flex items-center gap-1.5 text-xs font-medium">
      Installation method
      {info && <InstallMethodInfo message={info} />}
    </span>
  )
}

function InstallationMethodControl({
  title,
  selected,
  disabled,
  onChange,
  blocked,
}: {
  title: string
  selected: 'firmware' | 'sd-card'
  disabled: boolean
  onChange?: (method: 'firmware' | 'sd-card') => void
  blocked?: (method: 'firmware' | 'sd-card') => boolean
}) {
  return (
    <div className="inline-flex w-fit rounded-md border p-0.5" role="group" aria-label={`Installation method for ${title}`}>
      {([
        ['firmware', 'Firmware'],
        ['sd-card', 'SD card'],
      ] as const).map(([method, label]) => {
        const isSelected = selected === method
        const full = !disabled && !isSelected && blocked?.(method) === true
        return (
          <CapacityTooltip key={method} blocked={full}>
            <button
              type="button"
              disabled={disabled || full}
              aria-pressed={isSelected}
              onClick={() => onChange?.(method)}
              className={`rounded px-3 py-1.5 text-xs font-medium ${isSelected ? 'bg-primary text-primary-foreground' : 'text-muted-foreground hover:text-foreground'} disabled:cursor-not-allowed disabled:opacity-50`}
            >
              {label}
            </button>
          </CapacityTooltip>
        )
      })}
    </div>
  )
}

function PatchFeatureControls({ patch, model, selection, onChoose, blocked }: {
  patch: PatchInfo
  model: FirmwareModel | null
  selection: string
  onChoose: (feature: string, enabled: boolean) => void
  blocked: (selection: string) => boolean
}) {
  const active = enabledFeatures(selection, patch.featureGroups, patch.features)

  const control = (feature: PatchInfo['features'][number]) => {
    const peers = active.filter((item) => item.id !== feature.id && (!feature.group || item.group !== feature.group))
    const checked = active.some((item) => item.id === feature.id)
    const conflicts = peers.some((item) => item.conflicts?.includes(feature.id) || feature.conflicts?.includes(item.id))
    const disabled = (model !== null && !!feature.models?.length && !feature.models.includes(model)) || (!checked && conflicts)
    const full = !disabled && !checked && blocked(candidateFeature(patch, selection, feature))
    return (
      <CapacityTooltip key={feature.id} blocked={full}>
        <label className={`flex flex-col gap-1 py-1 text-sm ${disabled || full ? 'cursor-not-allowed opacity-55' : ''}`}>
          <span className="flex items-center gap-2">
            <input
              type={feature.group ? 'radio' : 'checkbox'}
              name={feature.group ? `${patch.id}-${feature.group}` : undefined}
              checked={checked}
              disabled={disabled || full}
              onChange={(event) => onChoose(feature.id, event.target.checked)}
            />
            {feature.label}
            {feature.models?.length ? <span className="text-muted-foreground text-xs">{feature.models.join(', ')} only</span> : null}
          </span>
          {feature.description && <span className="text-muted-foreground pl-5 text-xs leading-relaxed">{feature.description}</span>}
        </label>
      </CapacityTooltip>
    )
  }
  const dependencies = [...patch.dependencies, ...active.flatMap((feature) => feature.requires ?? [])]
  return (
    <div className="flex flex-col gap-2 py-2">
      {patch.featureGroups.map((group) => (
        <fieldset key={group.id} className="flex flex-col gap-1">
          <legend className="mb-1 text-xs font-medium">{group.label}</legend>
          {patch.features
            .filter((feature) => feature.group === group.id)
            .sort((a, b) => Number(!!a.models?.length) - Number(!!b.models?.length))
            .map(control)}
        </fieldset>
      ))}
      {patch.features.filter((feature) => !feature.group).map(control)}
      {dependencies.length > 0 && <span className="text-muted-foreground text-xs">
        Includes {Array.from(new Set(dependencies.map((item) => item.name))).join(', ')}
      </span>}
    </div>
  )
}

export default function App() {
  const [selected, setSelected] = useState<Set<string>>(
    () => new Set(PATCHES.map((patch) => patch.id)),
  )
  const [featureSelections, setFeatureSelections] = useState<Record<string, string>>({})
  const [loadFromSd, setLoadFromSd] = useState<Set<string>>(
    () => new Set(LOADABLE_PATCHES.map((patch) => patch.id)),
  )
  const [effectReplacements, setEffectReplacements] = useState<Record<string, string>>({
    room: '',
    spring: '',
  })
  const [enabledEffects, setEnabledEffects] = useState<Set<string>>(() => new Set())
  const [file, setFile] = useState<File | null>(null)
  const [model, setModel] = useState<FirmwareModel | null>(null)
  const [status, setStatus] = useState<Status>({ kind: 'idle' })
  const fileInputRef = useRef<HTMLInputElement>(null)
  const fileRequest = useRef(0)
  const downloadRevision = useRef(0)
  const selection = { selected, featureSelections, loadFromSd, effectReplacements, enabledEffects }
  const recipe = resolveSelection(selection, model)
  const { profile, hasEffectReplacements, requiredSd, requiredFirmware, installPatchLoader, sdPatchesToDownload } = recipe
  const capacity = usePatchCapacity(file, model, profile, installPatchLoader)
  const canDownload = file !== null && model !== null && (selected.size > 0 || hasEffectReplacements) &&
    !capacity.blocked && status.kind !== 'working'

  function wouldOverflow(changes: Partial<Selection>) {
    const proposed = resolveSelection({ ...selection, ...changes }, model)
    return capacity.cannotFit(proposed.profile, proposed.installPatchLoader)
  }

  function invalidateDownload() {
    downloadRevision.current += 1
    setStatus({ kind: 'idle' })
  }

  function togglePatch(id: string, checked: boolean) {
    const next = withSelection(selected, id, checked)
    if (checked && wouldOverflow({ selected: next })) return
    setSelected((previous) => withSelection(previous, id, checked))
    invalidateDownload()
  }

  async function chooseFeature(patch: string, feature: string, enabled: boolean) {
    const revision = downloadRevision.current
    try {
      const next = await choosePatchFeature(featureSelections[patch] ?? patch, feature, enabled)
      if (revision !== downloadRevision.current) return
      const features = { ...featureSelections, [patch]: next }
      if (enabled && wouldOverflow({ featureSelections: features })) return
      setFeatureSelections(features)
      invalidateDownload()
    } catch (error) {
      if (revision === downloadRevision.current) setStatus({ kind: 'error', message: error instanceof Error ? error.message : String(error) })
    }
  }

  function choosePatchDelivery(id: string, fromSd: boolean) {
    const next = withSelection(loadFromSd, id, fromSd)
    if (wouldOverflow({ loadFromSd: next })) return
    setLoadFromSd((previous) => withSelection(previous, id, fromSd))
    invalidateDownload()
  }

  async function handleFile(file: File | null) {
    const request = ++fileRequest.current
    setFile(file)
    setModel(null)
    setFeatureSelections({})
    invalidateDownload()
    if (!file) return
    try {
      const bytes = new Uint8Array(await file.arrayBuffer())
      const detected = await detectFirmwareModel(bytes)
      if (request !== fileRequest.current) return
      setModel(detected)
      setSelected(new Set(PATCHES.filter((patch) => patch.models.includes(detected)).map((patch) => patch.id)))
      setLoadFromSd(new Set(LOADABLE_PATCHES.filter((patch) => patch.models.includes(detected)).map((patch) => patch.id)))
      setEffectReplacements({ room: '', spring: '' })
      setEnabledEffects(new Set())
    } catch (error) {
      if (request !== fileRequest.current) return
      setStatus({ kind: 'error', message: error instanceof Error ? error.message : String(error) })
    }
  }

  function toggleEffect(id: string, enabled: boolean) {
    setEnabledEffects((previous) => {
      const next = new Set(previous)
      if (enabled) next.add(id)
      else next.delete(id)
      return next
    })
    if (!enabled) {
      setEffectReplacements((previous) => ({
        room: previous.room === id ? '' : previous.room,
        spring: previous.spring === id ? '' : previous.spring,
      }))
    }
    invalidateDownload()
  }

  function toggleEffectAssignment(id: string, slot: 'room' | 'spring') {
    const assigning = effectReplacements[slot] !== id
    const effects = { ...effectReplacements, [slot]: assigning ? id : '' }
    if (assigning && wouldOverflow({ effectReplacements: effects })) return
    setEffectReplacements(effects)
    setEnabledEffects((previous) => new Set(previous).add(id))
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
      if (hasEffectReplacements && model === 'L6max') {
        const file = await effectReplacementFile(import.meta.env.BASE_URL, effectReplacements)
        const response = await fetch(`${import.meta.env.BASE_URL}loadable-patches/${file}`)
        if (!response.ok) throw new Error("Couldn't load the selected effect replacements.")
        const fileName = file.split('/').pop()
        entries.push([`PATCHES/50-${fileName}`, new Uint8Array(await response.arrayBuffer())])
      }
      const files: Record<string, Uint8Array> = Object.fromEntries(entries)
      files[`${model}.BIN`] = outcome.package
      if (revision !== downloadRevision.current) return
      const archive = zipSync(files, { level: 0 })
      triggerDownload(archive, `${model}-firmware-update.zip`)
      setStatus({ kind: 'idle' })
    } catch (error) {
      if (revision === downloadRevision.current) setStatus({
        kind: 'error',
        message: error instanceof Error ? error.message : String(error),
      })
    }
  }

  return (
    <div className={`mx-auto flex min-h-svh max-w-2xl flex-col gap-8 px-4 py-10 sm:px-6 ${model ? 'pb-[calc(10rem+env(safe-area-inset-bottom))] sm:pb-32' : ''}`}>
      <header className="flex flex-col gap-3">
        <h1 className="text-3xl font-semibold tracking-tight">
          Zoom L6 / L6max Firmware Patches
        </h1>
        <p className="text-muted-foreground text-sm leading-relaxed">
          Add features to your Zoom L6 or L6max through a firmware update.{' '}
          <a
            className="underline underline-offset-3 hover:text-foreground"
            href="https://github.com/derekstavis/zoom-l6max"
            target="_blank"
            rel="noreferrer"
          >
            About this project
            <ExternalLink className="ml-0.5 inline size-3.5 align-text-top" />
          </a>
        </p>
      </header>

      <section className="flex flex-col gap-4" aria-labelledby="firmware-selection-title">
        <div className="flex flex-col gap-1">
          <h2 id="firmware-selection-title" className="text-xl font-semibold tracking-tight">
            Upload the original firmware
          </h2>
          <p className="text-muted-foreground text-sm leading-relaxed">
            Download the firmware update for your mixer from Zoom (
            <a
              className="underline underline-offset-3 hover:text-foreground"
              href="https://zoomcorp.com/en/us/digital-mixer-multi-track-recorders/digital-mixer-recorder/livetrak-l6-final/l6-support/"
              target="_blank"
              rel="noreferrer"
            >
              L6 support
            </a>{' '}
            or{' '}
            <a
              className="underline underline-offset-3 hover:text-foreground"
              href="https://zoomcorp.com/en/us/digital-mixer-multi-track-recorders/digital-mixer-recorder/livetrak-l6max/l6max-support/"
              target="_blank"
              rel="noreferrer"
            >
              L6max support
            </a>
            ) and drop it here.
          </p>
        </div>
        <Card>
          <CardContent>
            <input
              ref={fileInputRef}
              type="file"
              accept=".bin"
              className="hidden"
              onChange={(event) => {
                void handleFile(event.target.files?.[0] ?? null)
              }}
            />
            <button
              type="button"
              onClick={() => fileInputRef.current?.click()}
              className="border-input hover:bg-accent/50 flex w-full flex-col items-center gap-2 rounded-lg border border-dashed px-4 py-8 text-center transition-colors"
            >
              <Upload className="text-muted-foreground size-5" />
              <span className="text-sm font-medium">
                {file ? file.name : 'Click to choose a file'}
              </span>
              {model && (
                <span className="text-muted-foreground text-xs">Detected model: {model}</span>
              )}
              {file && (
                <span className="text-muted-foreground text-xs">
                  {(file.size / 1024).toFixed(0)} KB
                </span>
              )}
            </button>
            {!model && status.kind === 'error' && (
              <Alert className="mt-3" variant="destructive">
                <AlertTriangle />
                <AlertTitle>Couldn't read the firmware</AlertTitle>
                <AlertDescription>{status.message}</AlertDescription>
              </Alert>
            )}
          </CardContent>
        </Card>
      </section>

      <section className="flex flex-col gap-4" aria-labelledby="patch-selection-title">
        <div className="flex flex-col gap-1">
          <h2 id="patch-selection-title" className="text-xl font-semibold tracking-tight">
            2. Choose the patches
          </h2>
          <p className="text-muted-foreground text-sm leading-relaxed">
            Turn patches on, choose their installation method, and assign effects to Room and/or Spring.
          </p>
        </div>
        {installPatchLoader && (
          <Alert className="border-blue-200 bg-blue-50 text-blue-950 dark:border-blue-900 dark:bg-blue-950/40 dark:text-blue-100">
            <AlertTitle>Built-in vs SD card</AlertTitle>
            <AlertDescription className="text-blue-800 dark:text-blue-200">
              Reverting a built-in patch requires reverting to the original firmware, while SD card patches can be reverted by removing the SD card or the patch file.
            </AlertDescription>
          </Alert>
        )}
        {PATCHES.map((patch) => {
            const supported = model === null || patch.models.includes(model)
            const required = requiredSd.has(patch.id) || requiredFirmware.has(patch.id)
            const patchEnabled = selected.has(patch.id) || required
            const full = supported && !patchEnabled && wouldOverflow({ selected: withSelection(selected, patch.id, true) })
            const loadablePatch = LOADABLE_PATCHES.find((candidate) => candidate.id === patch.id)
            const canLoadFromSd = supported && patchEnabled && loadablePatch !== undefined
            const selectedForSd = requiredSd.has(patch.id) || (!required && canLoadFromSd && loadFromSd.has(patch.id))
            return (
              <Card key={patch.id} className="gap-0">
                <CardHeader className={supported ? '' : 'opacity-45'}>
                  <div className="flex items-center justify-between gap-3">
                    <div className="flex flex-col items-start gap-0.5">
                      <Label htmlFor={patch.id} className="text-sm font-medium">
                        {patch.title}
                      </Label>
                      <div className="text-muted-foreground text-xs">
                        v{patch.version} · <AuthorByline author={patch.author} />
                      </div>
                      {required && <span className="text-muted-foreground text-xs">Included with a selected patch or effect</span>}
                      {patch.dependencies.length > 0 && <span className="text-muted-foreground text-xs">Requires: {patch.dependencies.map((dependency) => `${dependency.name} v${dependency.version}`).join(", ")}</span>}
                    </div>
                    <CapacityTooltip blocked={full}>
                      <Switch
                        id={patch.id}
                        aria-label={`Enable ${patch.title}`}
                        checked={patchEnabled}
                        disabled={!supported || required || full}
                        onCheckedChange={(checked) => togglePatch(patch.id, checked)}
                      />
                    </CapacityTooltip>
                  </div>
                </CardHeader>
                <div
                  className={`grid transition-[grid-template-rows,opacity] duration-200 ease-in-out motion-reduce:transition-none ${patchEnabled ? 'grid-rows-[1fr] opacity-100' : 'grid-rows-[0fr] opacity-0'}`}
                  aria-hidden={!patchEnabled}
                  inert={!patchEnabled}
                >
                  <div className="min-h-0 overflow-hidden">
                    <CardContent className={`flex flex-col gap-1 pt-3 ${supported ? '' : 'opacity-45'}`}>
                      <p className="text-muted-foreground text-sm leading-relaxed">{patch.features.length > 0 ? patch.summary : patch.description}</p>
                      <a
                        className="text-muted-foreground mt-0.5 w-fit text-xs underline underline-offset-3 hover:text-foreground"
                        href={patch.readmeUrl}
                        target="_blank"
                        rel="noreferrer"
                      >
                        Read the docs
                      </a>
                      <ModelSupportTags models={patch.models} />
                      {supported && patchEnabled && patch.features.length > 0 && (
                        <PatchFeatureControls
                          patch={patch}
                          model={model}
                          selection={featureSelections[patch.id] ?? patch.id}
                          blocked={(candidate) => wouldOverflow({ featureSelections: { ...featureSelections, [patch.id]: candidate } })}
                          onChoose={(feature, enabled) => { void chooseFeature(patch.id, feature, enabled) }}
                        />
                      )}
                      {'demoImage' in patch && patch.demoImage && (
                        <img
                          src={`${import.meta.env.BASE_URL}demos/${patch.demoImage}`}
                          alt={`${patch.title} demo`}
                          className="mt-1 w-fit max-w-full rounded-md border"
                          loading="lazy"
                        />
                      )}
                      {'requestCommand' in patch && patch.requestCommand && (
                        <p className="bg-muted text-muted-foreground mt-1 w-fit rounded-md px-2 py-1 text-xs leading-relaxed">
                          {patch.requestCommand}
                        </p>
                      )}
                      {!supported && (
                        <p className="text-muted-foreground text-xs">Not available for {model}.</p>
                      )}
                      <div className="mt-1 flex items-center justify-between gap-4">
                        <InstallationMethodLabel
                          info={!loadablePatch ? 'This patch can only be installed through a firmware update.' : undefined}
                        />
                        <InstallationMethodControl
                          title={patch.title}
                          selected={selectedForSd ? 'sd-card' : 'firmware'}
                          disabled={!canLoadFromSd || required}
                          blocked={(method) => wouldOverflow({ loadFromSd: withSelection(loadFromSd, patch.id, method === 'sd-card') })}
                          onChange={(method) => choosePatchDelivery(patch.id, method === 'sd-card')}
                        />
                      </div>
                    </CardContent>
                  </div>
                </div>
              </Card>
            )
          })}
        {EFFECT_REPLACEMENTS.map((effect) => {
          const supported = model === null || effect.models.includes(model)
          const effectEnabled = enabledEffects.has(effect.id)
          const slots = ['room', 'spring'] as const
          const slotLabel = (slot: (typeof slots)[number]) => slot === 'room' ? 'Room' : 'Spring'
          const assignedSlots = slots.filter((slot) => effectReplacements[slot] === effect.id)
          const firstAssignedSlot = assignedSlots[0]
          const selectionLabel = assignedSlots.length === 0
            ? 'Choose slots'
            : assignedSlots.length === 1 && firstAssignedSlot
              ? slotLabel(firstAssignedSlot)
              : `${assignedSlots.length} slots selected`
          return (
            <Card key={effect.id} className="gap-0">
              <CardHeader className={supported ? '' : 'opacity-45'}>
                <div className="flex items-center justify-between gap-3">
                  <div className="flex flex-col items-start gap-0.5">
                    <Label htmlFor={`effect-enabled-${effect.id}`} className="text-sm font-medium">
                      {effect.title}
                    </Label>
                    <div className="text-muted-foreground text-xs">
                      v{effect.version} · <AuthorByline author={effect.author} />
                    </div>
                    {effect.dependencies.length > 0 && <span className="text-muted-foreground text-xs">Requires: {effect.dependencies.map((dependency) => `${dependency.name} v${dependency.version}`).join(", ")}</span>}
                  </div>
                  <Switch
                    id={`effect-enabled-${effect.id}`}
                    aria-label={`Enable ${effect.title}`}
                    checked={effectEnabled}
                    disabled={!supported}
                    onCheckedChange={(checked) => toggleEffect(effect.id, checked)}
                  />
                </div>
              </CardHeader>
              <div
                className={`grid transition-[grid-template-rows,opacity] duration-200 ease-in-out motion-reduce:transition-none ${effectEnabled ? 'grid-rows-[1fr] opacity-100' : 'grid-rows-[0fr] opacity-0'}`}
                aria-hidden={!effectEnabled}
                inert={!effectEnabled}
              >
                <div className="min-h-0 overflow-hidden">
                  <CardContent className={`flex flex-col gap-2 pt-3 ${supported ? '' : 'opacity-45'}`}>
                    <p className="text-muted-foreground text-sm leading-relaxed">{effect.description}</p>
                    {(effect.basedOn || effect.learnMore) && (
                      <div className="flex flex-wrap gap-x-4 gap-y-1 text-xs">
                        {effect.basedOn && (
                          <a
                            className="text-muted-foreground underline underline-offset-3 hover:text-foreground"
                            href={effect.basedOn.url}
                            target="_blank"
                            rel="noreferrer"
                          >
                            Based on {effect.basedOn.title}
                          </a>
                        )}
                        {effect.learnMore && (
                          <a
                            className="text-muted-foreground underline underline-offset-3 hover:text-foreground"
                            href={effect.learnMore.url}
                            target="_blank"
                            rel="noreferrer"
                          >
                            Learn about {effect.learnMore.title}
                          </a>
                        )}
                      </div>
                    )}
                    <a
                      className="text-muted-foreground mt-0.5 w-fit text-xs underline underline-offset-3 hover:text-foreground"
                      href={effect.readmeUrl}
                      target="_blank"
                      rel="noreferrer"
                    >
                      Read the docs
                    </a>
                    <ModelSupportTags models={effect.models} />
                    <div className="mt-1 flex flex-col gap-2">
                      <div className="flex items-center justify-between gap-4">
                        <InstallationMethodLabel info="This effect can only be installed from an SD card." />
                        <InstallationMethodControl
                          title={effect.title}
                          selected="sd-card"
                          disabled
                        />
                      </div>
                      <div className="flex items-center justify-between gap-4">
                      <span className="text-xs font-medium">Assign to</span>
                      <DropdownMenu.Root>
                        <DropdownMenu.Trigger asChild>
                          <Button
                            type="button"
                            variant="outline"
                            size="sm"
                            disabled={!supported}
                            aria-label={`Assign ${effect.title} to stock effects`}
                            className="min-w-36 justify-between"
                          >
                            <span>{selectionLabel}</span>
                            <ChevronDown aria-hidden="true" className="size-4 opacity-60" />
                          </Button>
                        </DropdownMenu.Trigger>
                        <DropdownMenu.Portal>
                          <DropdownMenu.Content
                            align="end"
                            sideOffset={4}
                            className="bg-popover text-popover-foreground z-50 min-w-48 overflow-hidden rounded-md border p-1 shadow-md"
                          >
                            <DropdownMenu.Label className="text-muted-foreground px-2 py-1.5 text-xs font-medium">
                              Replace stock effect
                            </DropdownMenu.Label>
                            {slots.map((slot) => {
                              const assigned = effectReplacements[slot] ?? ''
                              const isAssigned = assigned === effect.id
                              const assignedEffect = EFFECT_REPLACEMENTS.find((candidate) => candidate.id === assigned)
                              const unavailable = assigned !== '' && !isAssigned
                              const full = supported && !unavailable && !isAssigned &&
                                wouldOverflow({ effectReplacements: { ...effectReplacements, [slot]: effect.id } })
                              return (
                                <CapacityTooltip key={slot} blocked={full} focusable={false}>
                                  <DropdownMenu.CheckboxItem
                                    checked={isAssigned}
                                    disabled={!supported || unavailable || full}
                                    onCheckedChange={() => toggleEffectAssignment(effect.id, slot)}
                                    onSelect={(event) => event.preventDefault()}
                                    className="focus:bg-accent focus:text-accent-foreground relative flex w-full cursor-default select-none items-center rounded-sm py-1.5 pr-2 pl-8 text-sm outline-none before:absolute before:left-2 before:top-1/2 before:size-4 before:-translate-y-1/2 before:rounded-[3px] before:border before:border-input data-[state=checked]:before:border-primary data-[state=checked]:before:bg-primary data-[disabled]:pointer-events-none data-[disabled]:opacity-50"
                                  >
                                    <span>{slotLabel(slot)}</span>
                                    {unavailable && assignedEffect && (
                                      <span className="text-muted-foreground ml-auto pl-4 text-xs">
                                        Used by {assignedEffect.title}
                                      </span>
                                    )}
                                    <DropdownMenu.ItemIndicator className="absolute left-2 inline-flex items-center justify-center">
                                      <Check aria-hidden="true" className="text-primary-foreground size-4" />
                                    </DropdownMenu.ItemIndicator>
                                  </DropdownMenu.CheckboxItem>
                                </CapacityTooltip>
                              )
                            })}
                          </DropdownMenu.Content>
                        </DropdownMenu.Portal>
                      </DropdownMenu.Root>
                      </div>
                    </div>
                    {!supported && (
                      <p className="text-muted-foreground text-xs">Not available for {model}.</p>
                    )}
                  </CardContent>
                </div>
              </div>
            </Card>
          )
        })}
      </section>

      {file && model && <PatchCapacity
        ram={capacity.ram}
        stockRam={capacity.stockRam}
        rom={capacity.rom}
        stockRom={capacity.stockRom}
        error={status.kind === 'error' ? status.message : undefined}
        action={<CapacityTooltip blocked={capacity.blocked}>
          <Button type="button" size="lg" disabled={!canDownload} onClick={() => void downloadBundle()} className="w-full sm:w-auto">
            <Download aria-hidden="true" />
            {status.kind === 'working' ? 'Preparing…' : 'Download bundle'}
          </Button>
        </CapacityTooltip>}
      />}

      <section className="flex flex-col gap-4" aria-labelledby="apply-update-title">
        <div className="flex flex-col gap-1">
          <h2 id="apply-update-title" className="text-xl font-semibold tracking-tight">
            3. Install the update on your mixer
          </h2>
          <p className="text-muted-foreground text-sm leading-relaxed">
            Follow the steps for your model. Keep the mixer powered and leave the card in place until the update finishes.
          </p>
        </div>
        <Card>
          <CardContent className="flex flex-col gap-3">
            {model && (
              <p className="text-sm leading-relaxed">
                Unzip the downloaded bundle into the main folder of your SD card, then follow the steps below. It contains the firmware update{installPatchLoader && <> and a <code>PATCHES</code> folder with your SD card patches</>}.
              </p>
            )}
            {model && installPatchLoader && (
              <p className="text-sm leading-relaxed">
                If the card already has a <code>PATCHES</code> folder, delete it first so the new one replaces it. Patches left over from an earlier download can conflict with the new ones, and the mixer then skips them.
              </p>
            )}
            {model === null ? (
              <p className="text-muted-foreground text-sm">Upload your firmware above to see the instructions for your mixer.</p>
            ) : model === 'L6' ? (
              <>
                <ol className="text-sm leading-relaxed list-decimal space-y-2 pl-5">
                  <li>Connect power and insert the card.</li>
                  <li>Hold Play/Stop, then press and hold Power until the power light turns on.</li>
                  <li>Wait for the power light to blink rapidly green. Do not turn off the mixer or remove the card while it updates.</li>
                  <li>When the update is complete, turn the mixer off.</li>
                </ol>
                <a className="text-muted-foreground w-fit text-xs underline underline-offset-3 hover:text-foreground" href="https://zoomcorp.com/documents/3579/L6_Firmware_Update_Guide_EN.pdf" target="_blank" rel="noreferrer">
                  View Zoom&apos;s L6 update guide
                </a>
              </>
            ) : (
              <>
                <ol className="text-sm leading-relaxed list-decimal space-y-2 pl-5">
                  <li>Connect power, insert the card, and turn on the mixer. When asked, choose Execute to prepare the update. If not asked, open System → Firmware → Firmware Update from the menu.</li>
                  <li>Turn the mixer off, then turn it on again to start the update. Wait for the completion screen. Do not turn it off or remove the card while it updates.</li>
                  <li>Turn the mixer off after the update completes.</li>
                </ol>
                <a className="text-muted-foreground w-fit text-xs underline underline-offset-3 hover:text-foreground" href="https://zoomcorp.com/media/documents/L6max_Firmware_Update_Guide_EN.pdf" target="_blank" rel="noreferrer">
                  View Zoom&apos;s L6max update guide
                </a>
              </>
            )}
          </CardContent>
        </Card>
      </section>

      <footer className="text-muted-foreground mt-4 text-center text-xs">
        Not affiliated with or endorsed by Zoom Corporation. Experimental,
        independently developed firmware patches — use at your own risk.
      </footer>
    </div>
  )
}
