import { useState, type ReactNode } from 'react'
import { Check, Info, Link2 } from 'lucide-react'
import { Popover } from 'radix-ui'
import { CapacityTooltip } from '@/components/patch-capacity'
import { PatchDialog } from '@/components/patch-dialog'
import { PatchReadme } from '@/components/patch-readme'
import { PatchLink } from '@/components/patch-link'
import { PatchCategoryMark } from '@/components/patch-category-icon'
import { patchUrl, restorePatchLinkFocus } from '@/lib/patch-links'
import { Button } from '@/components/ui/button'
import { effectSlots, effectSlotName, enabledFeatures, isSystemPatch, patchDependents, patchDependencyLinks, type EffectReplacementInfo, type EffectSlot, type PatchGuide, type PatchInfo, type PatchRelationship } from '@/lib/patches'
import { choosePatchFeature, type FirmwareModel } from '@/lib/wasm'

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

type InstallMethod = 'firmware' | 'sd-card'
const installMethodDetails = {
  firmware: {
    title: 'Firmware update',
    description: 'The patch is built into the firmware update. To remove it, reinstall the original firmware.',
  },
  'sd-card': {
    title: 'SD card',
    description: 'The patch loads from the SD card. To remove it, delete the patch file or remove the card.',
  },
} as const

function InstallationMethodRow({ method, children }: { method?: InstallMethod; children?: ReactNode }) {
  return (
    <div className="flex flex-col gap-2">
      <h3 className="text-lg font-semibold">Installation method</h3>
      <div className="flex min-w-0 items-center gap-1.5">
        {method ? (
          <span className="inline-flex min-h-11 items-center rounded-lg border px-3.5 text-base font-medium">
            {installMethodDetails[method].title}
          </span>
        ) : children}
        <Popover.Root>
          <Popover.Trigger asChild>
            <Button type="button" variant="ghost" size="icon" aria-label="About installation methods">
              <Info aria-hidden="true" className="size-5" />
            </Button>
          </Popover.Trigger>
          <Popover.Portal>
            <Popover.Content align="center" sideOffset={8} collisionPadding={12} aria-label="Installation method information"
              className="bg-popover text-popover-foreground z-[70] w-80 max-w-[calc(100vw_-_1.5rem)] rounded-xl border p-4 text-base leading-relaxed shadow-xl">
              <div className="flex flex-col gap-3">
                {(method ? [method] : ['firmware', 'sd-card'] as const).map((key) => (
                  <div key={key}>
                    <h3 className="font-semibold">{installMethodDetails[key].title}</h3>
                    <p className="text-muted-foreground mt-1">{installMethodDetails[key].description}</p>
                  </div>
                ))}
              </div>
            </Popover.Content>
          </Popover.Portal>
        </Popover.Root>
      </div>
    </div>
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
  selected: InstallMethod
  disabled: boolean
  onChange?: (method: InstallMethod) => void
  blocked?: (method: InstallMethod) => boolean
}) {
  return (
    <div className="inline-flex w-fit rounded-lg border p-0.5" role="group" aria-label={`Installation method for ${title}`}>
      {([
        ['firmware', 'Firmware update'],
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
              className={`min-h-10 rounded-md px-3 py-1.5 text-base font-medium whitespace-nowrap max-[389px]:px-2 max-[359px]:text-sm min-[800px]:max-[880px]:px-2 ${isSelected ? 'bg-primary text-primary-foreground' : 'text-muted-foreground hover:text-foreground'} disabled:cursor-not-allowed disabled:opacity-50`}
            >
              {label}
            </button>
          </CapacityTooltip>
        )
      })}
    </div>
  )
}

function PatchFeatureControls({ patch, model, selection, onChoose, blocked, locked }: {
  patch: PatchInfo
  model: FirmwareModel | null
  selection: string
  onChoose: (feature: string, enabled: boolean) => void
  blocked: (selection: string) => boolean
  locked: boolean
}) {
  const active = enabledFeatures(selection, patch.featureGroups, patch.features)

  const control = (feature: PatchInfo['features'][number]) => {
    const peers = active.filter((item) => item.id !== feature.id && (!feature.group || item.group !== feature.group))
    const checked = active.some((item) => item.id === feature.id)
    const conflicts = peers.some((item) => item.conflicts?.includes(feature.id) || feature.conflicts?.includes(item.id))
    const disabled = locked || (model !== null && !!feature.models?.length && !feature.models.includes(model)) || (!checked && conflicts)
    const full = !disabled && !checked && blocked(candidateFeature(patch, selection, feature))
    return (
      <CapacityTooltip key={feature.id} blocked={full}>
        <label className={`flex min-h-11 flex-col gap-1.5 rounded-lg border px-3 py-2.5 text-base has-[:checked]:border-ring/60 ${disabled || full ? 'cursor-not-allowed opacity-55' : 'cursor-pointer hover:bg-muted/50'}`}>
          <span className="flex flex-wrap items-center gap-x-2 gap-y-1 font-medium">
            <input
              type={feature.group ? 'radio' : 'checkbox'}
              className="size-4 shrink-0"
              name={feature.group ? `${patch.id}-${feature.group}` : undefined}
              checked={checked}
              disabled={disabled || full}
              onChange={(event) => onChoose(feature.id, event.target.checked)}
            />
            {feature.label}
            {feature.models?.length ? <span className="text-muted-foreground text-sm font-normal">{feature.models.join(', ')} only</span> : null}
          </span>
          {feature.description && <span className="text-muted-foreground pl-6 leading-relaxed">{feature.description}</span>}
        </label>
      </CapacityTooltip>
    )
  }
  return (
    <div className="flex flex-col gap-3">
      {patch.featureGroups.map((group) => (
        <fieldset key={group.id} className="flex min-w-0 flex-col gap-2">
          <legend className="mb-2 text-lg font-semibold">{group.label}</legend>
          {patch.features
            .filter((feature) => feature.group === group.id)
            .sort((a, b) => Number(!!a.models?.length) - Number(!!b.models?.length))
            .map(control)}
        </fieldset>
      ))}
      {patch.features.filter((feature) => !feature.group).map(control)}
    </div>
  )
}

function PatchRelationships({ heading, links, onFollowPatch }: {
  heading: 'Depends on' | 'Used by'
  links: PatchRelationship[]
  onFollowPatch: (id: string) => void
}) {
  if (!links.length) return null
  return (
    <section aria-label={heading}>
      <h3 className="text-lg font-semibold">{heading}</h3>
      <ul className="mt-2 divide-y rounded-lg border">
        {links.map(({ id, title, details }) => (
          <li key={id}>
            <PatchLink patchId={id} onFollowPatch={onFollowPatch}
              className="hover:bg-muted/50 focus-visible:ring-ring block rounded-md px-3 py-2.5 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset">
              <span className="font-medium underline underline-offset-3">{title}</span>
              {details.length > 0 && <span className="text-muted-foreground mt-0.5 block text-sm">{details.join(' · ')}</span>}
            </PatchLink>
          </li>
        ))}
      </ul>
    </section>
  )
}

function PatchDialogByline({ version, author }: Pick<PatchInfo, 'version' | 'author'>) {
  return (
    <span className="text-muted-foreground inline-flex min-w-0 items-baseline gap-1 text-xs whitespace-nowrap sm:shrink-0 sm:text-sm">
      <span className="shrink-0 tabular-nums">v{version}</span>
      <span aria-hidden="true">·</span>
      <a className="hover:text-foreground truncate underline underline-offset-2"
        href={`https://github.com/${author}`} target="_blank" rel="noreferrer" title={`@${author}`}>
        @{author}
      </a>
    </span>
  )
}

export type PatchOptions = { selection: string; fromSd: boolean }
type PatchDraft = PatchOptions & { busy?: boolean; error?: string }

function OptionsFooter({ added, blocked, incomplete, onSave, onRemove }: {
  added: boolean; blocked: boolean; incomplete?: boolean; onSave: () => void; onRemove: () => void
}) {
  return (
    <div className="flex flex-wrap items-center justify-end gap-2">
      {added && <Button type="button" variant="destructive" size="sm" className="mr-auto" onClick={onRemove}>Remove</Button>}
      <CapacityTooltip blocked={blocked}>
        <Button type="button" size="sm" disabled={blocked || incomplete} onClick={onSave}>
          {added ? 'Save' : 'Add'}
        </Button>
      </CapacityTooltip>
    </div>
  )
}

interface DialogNavigation {
  session: number | null
  onOpenChange: (open: boolean) => void
  onFollowPatch: (id: string) => void
}

function CopyPatchLink({ id }: { id: string }) {
  const [feedback, setFeedback] = useState<'copied' | 'failed'>()
  async function copy() {
    try {
      await navigator.clipboard.writeText(patchUrl(id).href)
      setFeedback('copied')
    } catch {
      setFeedback('failed')
    }
  }
  const label = feedback === 'copied' ? 'Patch link copied' : 'Copy patch link'
  return (
    <div className="flex items-center gap-1">
      {feedback === 'failed' && <p className="max-w-28 text-xs" role="status">Copy the link from the address bar.</p>}
      <Button type="button" variant="ghost" size="icon" aria-label={label} title={label} onClick={() => { void copy() }}>
        {feedback === 'copied' ? <Check aria-hidden="true" /> : <Link2 aria-hidden="true" />}
      </Button>
      {feedback === 'copied' && <span className="sr-only" role="status">Patch link copied.</span>}
    </div>
  )
}

function PatchUsageGuide({ item, metadata, onFollowPatch }: {
  item: Pick<PatchGuide, 'readmePath' | 'readmeUrl'>
  metadata?: ReactNode
  onFollowPatch: (id: string) => void
}) {
  return (
    <>
      <h2 className="mb-4 text-xl font-semibold">How to use</h2>
      <PatchReadme path={item.readmePath} url={item.readmeUrl} metadata={metadata} onFollowPatch={onFollowPatch} />
    </>
  )
}

export function PatchGuideDialog({ item, metadata, unavailableFor, trigger, session, onOpenChange, onFollowPatch }: DialogNavigation & {
  item: PatchGuide
  metadata?: ReactNode
  unavailableFor?: FirmwareModel
  trigger?: ReactNode
}) {
  const system = isSystemPatch(item.id)
  const dependents = system ? patchDependents(item.id) : []
  return (
    <PatchDialog
      title={item.title}
      headerMetadata={<PatchDialogByline version={item.version} author={item.author} />}
      description={item.description}
      titleAdornment={<PatchCategoryMark category={item.category} />}
      guide={<PatchUsageGuide item={item} metadata={metadata} onFollowPatch={onFollowPatch} />}
      trigger={trigger}
      open={session !== null}
      onOpenChange={onOpenChange}
      onCloseAutoFocus={(event) => {
        restorePatchLinkFocus(event)
        if (!trigger && !event.defaultPrevented) {
          event.preventDefault()
          document.querySelector<HTMLButtonElement>('[aria-label="Patch categories"] [aria-pressed="true"]')?.focus()
        }
      }}
      headerAction={<CopyPatchLink key={session} id={item.id} />}
    >
      <div className="flex flex-col gap-5">
        <div>
          <h3 className="text-lg font-semibold">Availability</h3>
          <p className="text-muted-foreground mt-2 leading-relaxed">
            {system
              ? 'This patch isn’t offered on its own. It’s a system-level patch meant to be used by other patches.'
              : unavailableFor
                ? `This patch isn’t available for your ${unavailableFor}.`
                : 'This patch isn’t available to add here.'}
          </p>
        </div>
        <PatchRelationships heading="Used by" links={dependents} onFollowPatch={onFollowPatch} />
        <PatchRelationships heading="Depends on" links={patchDependencyLinks(item.id)} onFollowPatch={onFollowPatch} />
      </div>
    </PatchDialog>
  )
}

function GalleryOptionsDialog({ item, category, summary, metadata, added, session, onOpenChange, onFollowPatch, dependencies, actions, children }: DialogNavigation & {
  item: Pick<PatchInfo, 'id' | 'title' | 'description' | 'readmePath' | 'readmeUrl' | 'version' | 'author'>
  category: string
  summary?: string
  metadata?: ReactNode
  added: boolean
  dependencies: PatchRelationship[]
  actions: ReactNode
  children: ReactNode
}) {
  return (
    <PatchDialog
      title={item.title}
      headerMetadata={<PatchDialogByline version={item.version} author={item.author} />}
      description={summary ?? item.description}
      titleAdornment={<PatchCategoryMark category={category} />}
      guide={<PatchUsageGuide item={item} metadata={metadata} onFollowPatch={onFollowPatch} />}
      trigger={<Button type="button" size="sm" variant={added ? 'success' : 'default'}
        className="after:absolute after:inset-0 after:rounded-xl focus-visible:after:ring-2 focus-visible:after:ring-ring"
        aria-label={added ? `Added: ${item.title} (open options)` : `Add ${item.title}`}>
        {added ? <><Check aria-hidden="true" /> Added</> : 'Add'}
      </Button>}
      open={session !== null}
      onOpenChange={onOpenChange}
      onCloseAutoFocus={restorePatchLinkFocus}
      headerAction={session !== null && <CopyPatchLink key={session} id={item.id} />}
      actions={actions}
    >
      <div className="flex min-w-0 flex-col gap-5">
        {children}
        <PatchRelationships heading="Depends on" links={dependencies} onFollowPatch={onFollowPatch} />
      </div>
    </PatchDialog>
  )
}

export function PatchOptionsDialog({ patch, model, added, required, sdAvailable, firmwareAvailable, initial, blocked, onSave, onRemove, session, onOpenChange, onFollowPatch }: DialogNavigation & {
  patch: PatchInfo
  model: FirmwareModel | null
  added: boolean
  required: boolean
  sdAvailable: boolean
  firmwareAvailable: boolean
  initial: PatchOptions
  blocked: (options: PatchOptions) => boolean
  onSave: (options: PatchOptions) => void
  onRemove: () => void
}) {
  const [edit, setEdit] = useState<{ session: number; value: PatchDraft }>()
  const draft: PatchDraft | null = session === null ? null : edit?.session === session ? edit.value : initial

  function setDraft(value: PatchDraft) {
    if (session !== null) setEdit({ session, value })
  }
  const editable = !required
  const chooseMethod = firmwareAvailable && sdAvailable && editable
  const canSave = !added || chooseMethod || patch.features.length > 0
  const full = editable && draft !== null && blocked(draft)
  async function chooseFeature(feature: string, enabled: boolean) {
    if (session === null || !draft || draft.busy) return
    const pending = { session, value: { ...draft, busy: true, error: undefined } }
    setEdit(pending)
    try {
      const selection = await choosePatchFeature(draft.selection, feature, enabled)
      setEdit((current) => current === pending ? { session, value: { ...draft, selection, busy: false, error: undefined } } : current)
    } catch (error) {
      setEdit((current) => current === pending ? {
        session,
        value: { ...draft, busy: false, error: error instanceof Error ? error.message : String(error) },
      } : current)
    }
  }
  return (
    <GalleryOptionsDialog
      item={patch}
      dependencies={draft ? patchDependencyLinks(patch.id, draft.selection, model) : []}
      category={patch.category}
      summary={patch.summary}
      added={added || required}
      session={session}
      onOpenChange={onOpenChange}
      onFollowPatch={onFollowPatch}
      actions={editable && canSave && draft && <OptionsFooter added={added} blocked={full} incomplete={draft.busy || !!draft.error}
        onSave={() => { if (editable && !full && !draft.busy && !draft.error) { onSave(draft); onOpenChange(false) } }}
        onRemove={() => { onRemove(); onOpenChange(false) }} />}
    >
      {required && <p className="text-muted-foreground mb-3">Included automatically by another patch or effect.</p>}
      {draft && (
        <div className="flex min-w-0 flex-col gap-5">
          <InstallationMethodRow method={chooseMethod ? undefined : draft.fromSd ? 'sd-card' : 'firmware'}>
            {chooseMethod && <InstallationMethodControl title={patch.title} selected={draft.fromSd ? 'sd-card' : 'firmware'}
              disabled={!!draft.busy || !editable}
              blocked={(method) => blocked({ ...draft, fromSd: method === 'sd-card' })}
              onChange={(method) => setDraft({ ...draft, fromSd: method === 'sd-card', error: undefined })} />}
          </InstallationMethodRow>
          {patch.features.length > 0 && <PatchFeatureControls patch={patch} model={model} selection={draft.selection} locked={!!draft.busy || !editable}
            blocked={(selection) => blocked({ ...draft, selection })}
            onChoose={(feature, enabled) => { void chooseFeature(feature, enabled) }} />}
          {patch.requestCommand && <p className="bg-muted text-muted-foreground rounded-md px-3 py-2">{patch.requestCommand}</p>}
          {draft.error && <p role="alert" className="text-destructive">{draft.error}</p>}
        </div>
      )}
    </GalleryOptionsDialog>
  )
}

export function EffectOptionsDialog({ effect, current, ownedBy, blocked, onSave, onRemove, metadata, session, onOpenChange, onFollowPatch }: DialogNavigation & {
  effect: EffectReplacementInfo
  current: EffectSlot[]
  metadata?: ReactNode
  ownedBy: (slot: EffectSlot) => string | undefined
  blocked: (slots: EffectSlot[]) => boolean
  onSave: (slots: EffectSlot[]) => void
  onRemove: () => void
}) {
  const [edit, setEdit] = useState<{ session: number; value: EffectSlot[] }>()
  const draft = session === null ? null : edit?.session === session ? edit.value : current
  const added = current.length > 0
  const full = !!draft?.length && blocked(draft)
  return (
    <GalleryOptionsDialog
      item={effect}
      dependencies={patchDependencyLinks(effect.id, effect.packageId)}
      category={effect.category}
      added={added}
      metadata={metadata}
      session={session}
      onOpenChange={onOpenChange}
      onFollowPatch={onFollowPatch}
      actions={draft && <OptionsFooter added={added} blocked={full} incomplete={draft.length === 0}
        onSave={() => { if (!full && draft.length) { onSave(draft); onOpenChange(false) } }}
        onRemove={() => { onRemove(); onOpenChange(false) }} />}
    >
      {draft && <div className="flex flex-col gap-5">
        <InstallationMethodRow method="sd-card" />
        <fieldset className="flex flex-col gap-1.5">
          <legend className="mb-2 text-lg font-semibold">Replace stock effects</legend>
          {effectSlots.map((slot) => {
            const checked = draft.includes(slot)
            const next = checked ? draft.filter((candidate) => candidate !== slot) : [...draft, slot]
            const owner = ownedBy(slot)
            const slotFull = !owner && !checked && blocked(next)
            return (
              <CapacityTooltip key={slot} blocked={slotFull}>
                <label className="flex items-start min-h-11 gap-2 rounded-md border px-3 py-2.5 text-base has-[:disabled]:opacity-55">
                  <input type="checkbox" className="mt-0.5 size-4 shrink-0" checked={checked} disabled={!!owner || slotFull}
                    onChange={() => { if (session !== null) setEdit({ session, value: next }) }} />
                  <span>{effectSlotName(slot)}{owner && <span className="text-muted-foreground ml-2 text-sm">Used by {owner}</span>}</span>
                </label>
              </CapacityTooltip>
            )
          })}
        </fieldset>
      </div>}
    </GalleryOptionsDialog>
  )
}
