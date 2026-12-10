import catalog from '../generated/patch-catalog.json'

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
  models: readonly ('L6' | 'L6max')[]
  title: string
  author: string
  version: string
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
  models: readonly ('L6' | 'L6max')[]
  title: string
  description: string
  /** Versioned filename hosted under `public/loadable-patches/<model>/`. */
  fileName: string
  order: number
}

export const effectSlots = ['room', 'spring'] as const
export type EffectSlot = (typeof effectSlots)[number]
export const effectSlotName = (slot: EffectSlot) => slot === 'room' ? 'Room' : 'Spring'

export interface EffectReplacementInfo {
  id: string
  title: string
  author: string
  version: string
  description: string
  models: readonly ('L6' | 'L6max')[]
  packageId: string
  packageVersion: string
  readmePath: string
  readmeUrl: string
  basedOn: { title: string; url: string } | null
  learnMore: { title: string; url: string } | null
}

const readmePath = (patch: Package) => `patches/${patch.name}/${patch.readme}`
const readmeUrl = (patch: Package) => `https://github.com/derekstavis/zoom-l6-hacks/blob/main/${readmePath(patch)}`
const models = (values: string[]) => values as ('L6' | 'L6max')[]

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

// Website display names are independent of package IDs and build metadata.
const websitePatchTitles: Readonly<Partial<Record<string, string>>> = {
  'efx-loader': 'Custom effects',
  'menu-loader': 'Custom menus',
  'knob-dialog': 'Display knob values',
}

const websitePatchTitle = (patch: Package) => websitePatchTitles[patch.name] ?? patch.title

const visiblePackages = catalog.packages
  .filter((patch) => patch.website)
  .toSorted((left, right) => left.website_order - right.website_order)

export const PATCHES: PatchInfo[] = visiblePackages.map((patch) => ({
  id: patch.name,
  models: models(patch.models),
  title: websitePatchTitle(patch),
  author: patch.author,
  version: patch.version,
  features: (patch as Package & FeatureMetadata).features ?? [],
  featureGroups: (patch as Package & FeatureMetadata).feature_groups ?? [],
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
    title: websitePatchTitle(patch),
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
  title: websitePatchTitle(patch),
  description: patch.summary,
  author: patch.author,
  version: patch.version,
  category: patch.category || 'other',
  models: models(patch.models),
  readmePath: readmePath(patch),
  readmeUrl: readmeUrl(patch),
}))

// These uses are supplied by already-installed firmware patches, not by the
// package composer. Their READMEs describe the requirements for the SD example
// and optional menu items.
type LoaderIntegration = { detail: string; optional?: boolean }
const loaderIntegrations: Readonly<Partial<Record<string, Partial<Record<string, LoaderIntegration>>>>> = {
  'patch-loader': {
    'menu-loader': { detail: 'Listing SD patches in System → Patches', optional: true },
  },
  'menu-loader': {
    'config-example': { detail: 'System menu actions' },
    'midi-sync': { detail: 'Send MIDI State menu on L6max', optional: true },
  },
  'config-loader': {
    'config-example': { detail: 'Saving and reading the preference' },
  },
}

export type PatchRelationship = { id: string; title: string; details: string[] }

function dependencyDetails(
  patch: Package,
  dependencyId: string,
  selection: string | undefined,
  includeOptional: boolean,
): string[] | undefined {
  if (patch.name === dependencyId) return
  if (patch.requires.some((dependency) => dependency.name === dependencyId) ||
      (dependencyId === 'efx-loader' && patch.effects?.length)) return []

  const details = packageFeatures(patch, selection)
    .filter((feature) => feature.requires?.some((dependency) => dependency.name === dependencyId))
    .map((feature) => feature.label)
  if (dependencyId === 'patch-loader' && patch.sd_card_models.length > 0) {
    details.push('When installed in SD card')
  }
  const integration = loaderIntegrations[dependencyId]?.[patch.name]
  if (integration && (!integration.optional || includeOptional)) details.push(integration.detail)
  return details.length > 0 ? details : undefined
}

export function isLoaderPatch(id: string): boolean {
  return id.endsWith('-loader')
}

function relationshipOrder(left: PatchRelationship, right: PatchRelationship): number {
  return Number(isLoaderPatch(left.id)) - Number(isLoaderPatch(right.id)) ||
    left.title.localeCompare(right.title)
}

export function loaderDependents(loaderId: string): PatchRelationship[] {
  return catalog.packages.flatMap((patch) => {
    const details = dependencyDetails(patch, loaderId, undefined, true)
    if (!details) return []
    const items = patch.effects?.length ? patch.effects : [{ id: patch.name, title: websitePatchTitle(patch) }]
    return items.map(({ id, title }) => ({ id, title, details }))
  }).sort(relationshipOrder)
}

/** Requirements for the selected features, plus any conditional SD card requirement. */
export function patchDependencyLinks(id: string, selection?: string): PatchRelationship[] {
  const packageId = EFFECT_REPLACEMENTS.find((effect) => effect.id === id)?.packageId ?? id
  const patch = catalog.packages.find((item) => item.name === packageId)
  if (!patch) return []
  return PATCH_GUIDES.flatMap(({ id, title }) => {
    const details = dependencyDetails(patch, id, selection, false)
    return details ? [{ id, title, details }] : []
  }).sort(relationshipOrder)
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
): Promise<string> {
  const response = await fetch(`${baseUrl}loadable-patches/manifest.json`)
  if (!response.ok) throw new Error("Couldn't load the SD module list.")
  const manifest = (await response.json()) as {
    effect_replacements: { room: string; spring: string; file: string }[]
  }
  const room = replacements.room || 'stock'
  const spring = replacements.spring || 'stock'
  const entry = manifest.effect_replacements.find(
    (bundle) => bundle.room === room && bundle.spring === spring,
  )
  if (!entry) throw new Error(`No effect bundle for room ${room} and spring ${spring}.`)
  return entry.file
}
