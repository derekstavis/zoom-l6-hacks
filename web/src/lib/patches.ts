import catalog from '../generated/patch-catalog.json'
import type { FirmwareModel } from '@/lib/wasm'

type Package = (typeof catalog.packages)[number]

interface PatchFeature {
  id: string
  label: string
  description?: string
  group?: string
  models?: string[]
  requires?: { name: string; version: string }[]
  conflicts?: string[]
}

interface FeatureGroup {
  id: string
  label: string
  default: string
  selection: 'one'
}

type FeatureMetadata = { features?: PatchFeature[]; feature_groups?: FeatureGroup[] }

function packageFeatures(patch: Package | undefined, selection?: string): PatchFeature[] {
  const metadata = patch as FeatureMetadata | undefined
  const features = metadata?.features ?? []
  return selection === undefined ? features : enabledFeatures(selection, metadata?.feature_groups ?? [], features)
}

export function enabledFeatures(selection: string, groups: FeatureGroup[], features: PatchFeature[]): PatchFeature[] {
  const ids = new Set(selection.split('+').slice(1))
  for (const group of groups) {
    if (!features.some((feature) => feature.group === group.id && ids.has(feature.id))) ids.add(group.default)
  }
  return features.filter((feature) => ids.has(feature.id))
}

export interface PatchInfo {
  id: string
  models: readonly FirmwareModel[]
  title: string
  author: string
  version: string
  firmwareModels: readonly FirmwareModel[]
  sdModels: readonly FirmwareModel[]
  features: PatchFeature[]
  featureGroups: FeatureGroup[]
  description: string
  summary: string
  category: string
  readmePath: string
  readmeUrl: string
  demoImage?: string
  requestCommand?: string
}

export interface LoadablePatchInfo {
  id: string
  models: readonly FirmwareModel[]
  title: string
  description: string
  /** Versioned filename hosted under `public/loadable-patches/<model>/`. */
  fileName: string
  order: number
}

type ModelInfo = (typeof catalog.models)[number]
export const mixerModels = catalog.models as (ModelInfo & { id: FirmwareModel })[]
export const mixerInfo = (model: FirmwareModel) => mixerModels.find((info) => info.id === model)
export const effectSlots = [...new Set(mixerModels.flatMap((model) => model.effect_slots.map((slot) => slot.id)))]
export type EffectSlot = (typeof effectSlots)[number]
export const effectSlotName = (id: EffectSlot) => mixerModels
  .flatMap((model) => model.effect_slots).find((slot) => slot.id === id)?.label ?? id

export interface EffectReplacementInfo {
  id: string
  title: string
  author: string
  version: string
  description: string
  models: readonly FirmwareModel[]
  category: string
  packageId: string
  packageVersion: string
  readmePath: string
  readmeUrl: string
  basedOn: { title: string; url: string } | null
  learnMore: { title: string; url: string } | null
}

const readmePath = (patch: Package) => `patches/${patch.name}/${patch.readme}`
const readmeUrl = (patch: Package) => `https://github.com/derekstavis/zoom-l6-hacks/blob/main/${readmePath(patch)}`
const models = (values: string[]) => values as FirmwareModel[]

/** Dependencies included in the same firmware image or SD module as their consumers. */
export function patchDependencies(roots: Iterable<string>): Set<string> {
  const packages = new Map(catalog.packages.map((pkg) => [pkg.name, pkg]))
  const dependencies = new Set<string>()
  const rootsByPackage = new Map([...roots].map((selection) => [selection.split('+')[0], selection]))
  const visit = (name: string) => {
    const selection = rootsByPackage.get(name.split('+')[0]) ?? name
    const patch = packages.get(selection.split('+')[0])
    const active = packageFeatures(patch, selection)
    for (const dependency of [...(patch?.requires ?? []), ...active.flatMap((feature) => feature.requires ?? [])]) {
      if (!dependencies.has(dependency.name)) {
        dependencies.add(dependency.name)
        visit(dependency.name)
      }
    }
  }
  for (const root of rootsByPackage.values()) visit(root)
  return dependencies
}

function galleryFeatureOptions(patch: Package): Pick<PatchInfo, 'features' | 'featureGroups'> {
  const metadata: FeatureMetadata = patch as Package & FeatureMetadata
  // Looper's transport profiles are build and emulator options. The gallery uses the live default.
  const visibleGroup = (group?: string) => patch.name !== 'looper' || group !== 'transport'
  return {
    features: (metadata.features ?? []).filter((feature) => visibleGroup(feature.group)),
    featureGroups: (metadata.feature_groups ?? []).filter((group) => visibleGroup(group.id)),
  }
}

const visiblePackages = catalog.packages
  .filter((patch) => patch.visible && patch.category !== 'system')
  .toSorted((left, right) => left.website_order - right.website_order)

export const PATCHES: PatchInfo[] = visiblePackages.map((patch) => ({
  id: patch.name,
  models: models(patch.models),
  title: patch.title,
  firmwareModels: (patch as Package & { wasm_dependency_only?: boolean }).wasm_dependency_only ? [] : models(patch.wasm_models),
  sdModels: models(patch.website_sd_models),
  author: patch.author,
  version: patch.version,
  ...galleryFeatureOptions(patch),
  description: patch.description,
  summary: patch.summary,
  category: patch.category || 'other',
  readmePath: readmePath(patch),
  readmeUrl: readmeUrl(patch),
  ...(patch.demo_image ? { demoImage: patch.demo_image } : {}),
  ...(patch.request_command ? { requestCommand: patch.request_command } : {}),
}))

/** Packages with published SD binaries for the website's installation flow. */
export const LOADABLE_PATCHES: LoadablePatchInfo[] = visiblePackages
  .filter((patch) => patch.website_sd_models.length > 0)
  .map((patch) => ({
    id: patch.name,
    models: models(patch.website_sd_models),
    title: patch.title,
    description: patch.description,
    fileName: patch.file_name,
    order: patch.order,
  }))

export const EFFECT_REPLACEMENTS: EffectReplacementInfo[] = catalog.packages
  .flatMap((patch) =>
    (patch.effects ?? []).map((effect) => ({
      id: effect.id,
      title: effect.title,
      author: patch.author,
      version: patch.version,
      description: patch.description,
      models: models(patch.models),
      category: patch.category ?? 'other',
      packageId: patch.name,
      packageVersion: patch.version,
      readmePath: readmePath(patch),
      readmeUrl: readmeUrl(patch),
      basedOn: effect.based_on,
      learnMore: effect.learn_more,
    })),
  )

export type PatchGuide = Pick<PatchInfo, 'id' | 'title' | 'description' | 'models' | 'readmePath' | 'readmeUrl' | 'category' | 'author' | 'version'>

export const PATCH_GUIDES: PatchGuide[] = catalog.packages.map((patch) => ({
  id: patch.name,
  title: patch.title,
  description: patch.summary,
  author: patch.author,
  version: patch.version,
  category: patch.category || 'other',
  models: models(patch.models),
  readmePath: readmePath(patch),
  readmeUrl: readmeUrl(patch),
}))

export type PatchRelationship = { id: string; title: string; details: string[] }
type Relationship = (typeof catalog.relationships)[number]

const guides = new Map(PATCH_GUIDES.map((guide) => [guide.id, guide]))
const packages = new Map(catalog.packages.map((patch) => [patch.name, patch]))

export const isSystemPatch = (id: string) => guides.get(id)?.category === 'system'

function relationshipOrder(left: PatchRelationship, right: PatchRelationship): number {
  const isSystem = (id: string) => isSystemPatch(EFFECT_REPLACEMENTS.find((effect) => effect.id === id)?.packageId ?? id)
  return Number(isSystem(left.id)) - Number(isSystem(right.id)) || left.title.localeCompare(right.title)
}

function relationshipDetails(edge: Relationship): string[] {
  const labels: string[] = []
  const when = edge.when
  const feature = when?.feature && packageFeatures(packages.get(edge.from)).find((item) => item.id === when.feature)
  if (feature) labels.push(feature.label)
  if (when?.install_method === 'sd-card') labels.push('When installed in SD card')
  if (edge.purpose) labels.push(edge.kind === 'peer-optional' ? `Optional · ${edge.purpose}` : edge.purpose)
  return labels
}

function collectRelationships(edges: Relationship[], targets: (edge: Relationship) => { id: string; title: string }[]) {
  const results = new Map<string, PatchRelationship>()
  for (const edge of edges) {
    for (const { id, title } of targets(edge)) {
      const details = relationshipDetails(edge)
      const previous = results.get(id)
      if (!previous) results.set(id, { id, title, details })
      else previous.details = !previous.details.length || !details.length ? [] : [...new Set([...previous.details, ...details])]
    }
  }
  return [...results.values()].sort(relationshipOrder)
}

export function patchDependents(id: string): PatchRelationship[] {
  return collectRelationships(catalog.relationships.filter((edge) => edge.to === id), (edge) => {
    const effects = EFFECT_REPLACEMENTS.filter((effect) => effect.packageId === edge.from)
    const guide = guides.get(edge.from)
    return effects.length ? effects : guide ? [guide] : []
  })
}

export function patchDependencyLinks(id: string, selection?: string, model?: FirmwareModel | null): PatchRelationship[] {
  const packageId = EFFECT_REPLACEMENTS.find((effect) => effect.id === id)?.packageId ?? id
  const active = new Set(packageFeatures(packages.get(packageId), selection).map((feature) => feature.id))
  const edges = catalog.relationships.filter((edge) =>
    edge.from === packageId && edge.kind !== 'peer-optional' &&
    (!edge.when?.feature || active.has(edge.when.feature)) &&
    (!model || !edge.when?.models || edge.when.models.includes(model)))
  return collectRelationships(edges, (edge) => {
    const guide = guides.get(edge.to)
    return guide ? [guide] : []
  })
}

export function patchIdForReadmeLink(href: string): string | undefined {
  const resolved = new URL(href)
  if (resolved.origin !== 'https://github.com') return
  const path = resolved.pathname.match(/^\/derekstavis\/zoom-(?:l6-hacks|l6max)\/(?:blob|tree)\/.+?\/(patches\/.+)$/)?.[1]
  if (!path) return
  const guide = PATCH_GUIDES.find((item) => item.readmePath === path || `patches/${item.id}` === path.replace(/\/$/, ''))
  if (!guide) return
  return EFFECT_REPLACEMENTS.find((effect) => effect.packageId === guide.id)?.id ?? guide.id
}

/**
 * The hosted bundle for a room/spring assignment, as a path under
 * `public/loadable-patches/`. `l6patch prebuilt` names the bundles and lists
 * every one in the manifest, so the site never rebuilds those names.
 */
export async function effectReplacementFile(
  baseUrl: string,
  replacements: Record<string, string>,
): Promise<{ file: string; order: number }> {
  const response = await fetch(`${baseUrl}loadable-patches/manifest.json`)
  if (!response.ok) throw new Error("Couldn't load the SD module list.")
  const manifest = (await response.json()) as {
    effect_replacements: Record<string, string>[]
  }
  const entry = manifest.effect_replacements.find((bundle) =>
    effectSlots.every((slot) => bundle[slot] === (replacements[slot] || catalog.stock_effect)))
  if (!entry) throw new Error("Couldn't load the selected effect assignments.")
  return { file: entry.file, order: catalog.effect_bundle_order }
}
