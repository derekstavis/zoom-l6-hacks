import { useEffect, useMemo, useState } from 'react'
import { patchedMainLength, stockFirmwareCapacity, type FirmwareModel, type StockFirmwareCapacity } from '@/lib/wasm'

import { readAccounting, type MeasurementTable, type Profile } from '@/lib/capacity-data'

export type { Profile } from '@/lib/capacity-data'

const stockProfile: Profile = { firmware: [], sd: [], effects: {} }

function profileKey({ firmware, sd, effects }: Profile): string {
  return JSON.stringify({
    firmware: [...firmware].sort(),
    sd: [...sd].sort(),
    effects: Object.fromEntries(Object.entries(effects).filter(([, name]) => name).sort()),
  })
}

function measurementKey(profile: Profile, loader: boolean) {
  return JSON.stringify([profileKey(profile), loader])
}

let measuredData: Promise<MeasurementTable | null> | undefined

function loadMeasurements(): Promise<MeasurementTable | null> {
  const json = async (path: string) => {
    const response = await fetch(import.meta.env.BASE_URL + path)
    if (!response.ok) throw new Error('Missing capacity data')
    return response.json()
  }
  return measuredData ??= Promise.all([json('loadable-patches/accounting.json'), json('loadable-patches/manifest.json')])
    .then(([data, manifest]) => readAccounting(data, manifest))
    .catch(() => null)
}

function isRomCapacityError(error: unknown) {
  return /exceeds observed application slot|overlaps the Patch loader's module region|overlap.*non-erased|overwrite non-erased/i.test(String(error))
}

export function usePatchCapacity(file: File | null, model: FirmwareModel | null, profile: Profile, loader: boolean) {
  const selection = profileKey(profile)
  const key = JSON.stringify([selection, loader])
  const [loadedStock, setStock] = useState<{ file: File; bytes: Uint8Array; layout: StockFirmwareCapacity }>()
  const [data, setData] = useState<MeasurementTable | null>(null)
  const [rom, setRom] = useState<{ key: string; file: File; bytes: number | null; overflow?: boolean } | null>(null)

  useEffect(() => {
    if (!file || !model) return
    let active = true
    file.arrayBuffer()
      .then(async (buffer) => {
        const bytes = new Uint8Array(buffer)
        return { file, bytes, layout: await stockFirmwareCapacity(bytes) }
      })
      .then((value) => { if (active) setStock(value) }, () => {})
    loadMeasurements().then((value) => { if (active) setData(value) })
    return () => { active = false }
  }, [file, model])

  const stock = loadedStock?.file === file ? loadedStock : undefined
  const rows = useMemo(() => {
    const index = new Map<string, MeasurementTable["rows"][number]>()
    if (stock && data?.generator === stock.layout.source) {
      for (const row of data.rows) {
        if (row.model !== model) continue
        const loader = row.loader
        index.set(measurementKey(row, loader), row)
      }
    }
    return index
  }, [stock, model, data])
  function lookup(candidate: Profile, withLoader: boolean) {
    return rows.get(measurementKey(candidate, withLoader))
  }
  const baseline = lookup(stockProfile, false)
  const measured = lookup(profile, loader)
  useEffect(() => {
    if (!stock || measured) return
    const { firmware } = JSON.parse(selection) as Profile
    if (firmware.length === 0 && !loader) return
    let active = true
    // Coalesce rapid toggle changes before asking WASM to compose the image.
    const timer = window.setTimeout(() => {
      patchedMainLength(stock.bytes, firmware, loader).then(
        (bytes) => { if (active) setRom({ key, file: stock.file, bytes }) },
        (error: unknown) => { if (active) setRom({ key, file: stock.file, bytes: null, overflow: isRomCapacityError(error) }) },
      )
    }, 80)
    return () => { active = false; window.clearTimeout(timer) }
  }, [stock, measured, selection, loader, key])

  const currentRom = rom?.key === key && rom.file === file ? rom : undefined
  const mainBytes = measured?.main_image_bytes ?? (currentRom
    ? currentRom.bytes ?? undefined
    : !loader && profile.firmware.length === 0 ? stock?.layout.main_image_bytes : undefined)
  const slot = stock?.layout.main_slot_bytes
  const stockMain = stock?.layout.main_image_bytes

  function cannotFit(candidate: Profile, withLoader: boolean) {
    const row = lookup(candidate, withLoader)
    if (!row) return false
    return row.heap_peak_used_bytes >= row.heap_total_bytes ||
      (slot !== undefined && row.main_image_bytes > slot)
  }

  return {
    ram: measured && measured.heap_total_bytes - measured.heap_peak_used_bytes,
    stockRam: baseline && baseline.heap_total_bytes - baseline.heap_peak_used_bytes,
    rom: currentRom?.overflow ? 0 : slot !== undefined && mainBytes !== undefined ? slot - mainBytes : undefined,
    stockRom: slot !== undefined && stockMain !== undefined ? slot - stockMain : undefined,
    blocked: cannotFit(profile, loader) || currentRom?.overflow === true,
    cannotFit,
  }
}
