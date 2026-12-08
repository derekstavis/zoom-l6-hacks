// `src/wasm/generated/` is built from `tools/patch-wasm` by
// `npm run wasm:build` (also run automatically before `dev`/`build`); it is
// not committed. See web/README.md.
import init, {
  applyPatches as applyPatchesWasm,
  detectModel as detectFirmwareModelWasm,
  featureSelection as featureSelectionWasm,
  firmwarePayloadSize as firmwarePayloadSizeWasm,
} from '../wasm/generated/patch_wasm.js'

let ready: Promise<void> | null = null

function ensureReady(): Promise<void> {
  ready ??= init().then(() => undefined)
  return ready
}

export interface AppliedPatch {
  name: string
  payload_address: string
  payload_length: number
}

export interface PatchReport {
  patched_sha256: string
  image_length: number
  patches: AppliedPatch[]
  update_sha256: string
  version: string
  usage: string
}

export interface PatchOutcome {
  package: Uint8Array
  report: PatchReport
}

/**
 * Applies `selected` patches (a non-empty subset of the three patch ids) to
 * `packageBytes` — a full Zoom update package — entirely in this browser
 * tab. Throws with a readable message on anything from an unrecognized
 * firmware to a corrupt upload.
 */
export async function applyPatches(
  packageBytes: Uint8Array,
  selected: string[],
  installPatchLoader = false,
): Promise<PatchOutcome> {
  await ensureReady()
  const result = applyPatchesWasm(packageBytes, selected, installPatchLoader)
  const report = JSON.parse(result.reportJson) as PatchReport
  return { package: result.package, report }
}

export type FirmwareModel = 'L6' | 'L6max'

export async function detectFirmwareModel(packageBytes: Uint8Array): Promise<FirmwareModel> {
  await ensureReady()
  return detectFirmwareModelWasm(packageBytes) as FirmwareModel
}

export async function choosePatchFeature(selection: string, feature: string, enabled: boolean): Promise<string> {
  await ensureReady()
  return featureSelectionWasm(selection, feature, enabled)
}

export async function firmwarePayloadSize(model: FirmwareModel, selected: string[]): Promise<number> {
  await ensureReady()
  return firmwarePayloadSizeWasm(model, selected, false)
}
