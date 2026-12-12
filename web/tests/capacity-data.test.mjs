import assert from 'node:assert/strict'
import test from 'node:test'
import { readAccounting } from '../src/lib/capacity-data.ts'

const manifest = { accounting_assets_sha256: 'assets', generator_source_sha256: 'generator' }
const boot = (peak) => ({
  main_fixture_bytes: 100,
  main_slot_bytes: 200,
  heap: { total_bytes: 400, peak_used_bytes: peak, counters: { minimum_ever_free: 400 - peak } },
})
const entry = {
  case: 'patches-l6max_midi-sync.sd.prebuilt', model: 'l6max', backend: 'headless',
  outcome: 'PASS', phase: 'execute', resources: {
    selection: { firmware: [], sd_bundle: ['midi-sync'], sd_bundle_mode: 'website', effects: {} },
    resident_free_bytes: 0,
    boots: [boot(101), boot(80)],
  },
}
const report = { schema: 1, outcome: 'PASS', sources: { assets: 'assets' }, cases: [entry] }

test('uses the largest peak across boots for an exact prebuilt selection', () => {
  const row = readAccounting(report, manifest).rows[0]
  assert.equal(row.heap_peak_used_bytes, 101)
  assert.equal(row.main_image_bytes, 100)
  assert.equal(row.resident_free_bytes, 0)
  assert.equal(row.loader, true)
  assert.deepEqual(row.sd, ['midi-sync'])
})

test('shows unmeasured for stale, absent, or incomplete evidence', () => {
  assert.equal(readAccounting(report, { ...manifest, accounting_assets_sha256: 'stale' }), null)
  assert.equal(readAccounting(null, manifest), null)
  assert.equal(readAccounting({ ...report, cases: [] }, manifest), null)
  assert.equal(readAccounting({ ...report, outcome: 'FAIL' }, manifest), null)
  assert.equal(readAccounting({ ...report, cases: [{ ...entry, resources: null }] }, manifest), null)
})

test('leaves capacity to the live builder for older measurements', () => {
  const resources = { ...entry.resources, resident_free_bytes: undefined }
  const row = readAccounting({ ...report, cases: [{ ...entry, resources }] }, manifest).rows[0]
  assert.equal(row.resident_free_bytes, undefined)
  assert.equal(row.heap_peak_used_bytes, 101)
})
