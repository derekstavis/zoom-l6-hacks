// Translate the canonical l6test report without exposing its layout to the UI.
export interface Profile {
  firmware: string[]
  sd: string[]
  effects: Record<string, string>
}

interface Measurement extends Profile {
  loader: boolean
  model: 'L6' | 'L6max'
  heap_total_bytes: number
  heap_peak_used_bytes: number
  main_image_bytes: number
  main_slot_bytes: number
  resident_free_bytes?: number
}

export interface MeasurementTable {
  generator: string
  rows: Measurement[]
}

type Fields = Record<string, unknown>
const record = (value: unknown): Fields | undefined =>
  value && typeof value === 'object' && !Array.isArray(value) ? value as Fields : undefined
const strings = (value: unknown): string[] | undefined =>
  Array.isArray(value) && value.every((entry) => typeof entry === 'string') ? value : undefined
const count = (value: unknown): number | undefined =>
  typeof value === 'number' && Number.isSafeInteger(value) && value >= 0 ? value : undefined

function row(value: unknown): Measurement | undefined {
  const entry = record(value)
  if (entry?.outcome !== 'PASS' || entry.phase !== 'execute' || entry.backend !== 'headless') return
  const model = entry.model === 'l6max' ? 'L6max' : entry.model === 'l6' ? 'L6' : undefined
  if (!model || typeof entry.case !== 'string' || !entry.case.startsWith(`${entry.model}.matrix.prebuilt.`)) return
  const resources = record(entry.resources)
  const selection = record(resources?.selection)
  if (!selection || selection.update_lifecycle || strings(selection.update_firmware)?.length) return
  const firmware = strings(selection.firmware)
  const sd = selection.sd_bundle === null ? [] : strings(selection.sd_bundle)
  const effects = record(selection.effects)
  if (!firmware || !sd || !effects || !strings(Object.values(effects))) return
  if (selection.sd_bundle !== null && selection.sd_bundle_mode !== 'website') return
  const boots = resources?.boots
  if (!Array.isArray(boots) || !boots.length) return
  let sizes: Pick<Measurement, 'main_slot_bytes' | 'main_image_bytes' | 'heap_total_bytes'> | undefined
  let peak = 0
  for (const value of boots) {
    const boot = record(value)
    const heap = record(boot?.heap)
    const main = count(boot?.main_fixture_bytes)
    const slot = count(boot?.main_slot_bytes)
    const total = count(heap?.total_bytes)
    const used = count(heap?.peak_used_bytes)
    const minimum = count(record(heap?.counters)?.minimum_ever_free)
    if (!main || !slot || !total || used === undefined || minimum === undefined ||
        main > slot || used !== total - minimum) return
    if (sizes && (sizes.main_image_bytes !== main || sizes.main_slot_bytes !== slot || sizes.heap_total_bytes !== total)) return
    sizes = { main_image_bytes: main, main_slot_bytes: slot, heap_total_bytes: total }
    peak = Math.max(peak, used)
  }
  if (!sizes) return
  return {
    ...sizes, firmware, sd, effects: effects as Record<string, string>,
    resident_free_bytes: count(resources?.resident_free_bytes),
    loader: selection.sd_bundle !== null, model, heap_peak_used_bytes: peak,
  }
}

export function readAccounting(input: unknown, published: unknown): MeasurementTable | null {
  const data = record(input)
  const manifest = record(published)
  if (data?.schema !== 2 || data.outcome !== 'PASS' || !Array.isArray(data.cases) ||
      typeof manifest?.accounting_assets_sha256 !== 'string' ||
      typeof manifest.generator_source_sha256 !== 'string' ||
      record(data.sources)?.assets !== manifest.accounting_assets_sha256) return null
  const rows = data.cases.map(row).filter((value): value is Measurement => value !== undefined)
  return rows.length ? { generator: manifest.generator_source_sha256, rows } : null
}
