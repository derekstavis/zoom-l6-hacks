import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'
import test from 'node:test'
import sharp from 'sharp'
import { patchIdFromUrl, patchPath } from '../src/lib/patch-paths.ts'

const site = 'https://l6-patches.stavis.me'
const dist = new URL('../dist/', import.meta.url)

test('new patch URLs and legacy query links resolve to the same patch', () => {
  assert.equal(patchIdFromUrl(new URL(patchPath('midi-sync'), site)), 'midi-sync')
  assert.equal(patchIdFromUrl(new URL('/?patch=midi-sync', site)), 'midi-sync')
  assert.equal(patchIdFromUrl(new URL('/', site)), null)
})

for (const [route, id] of [
  ['knob-dialog', 'knob-dialog'],
  ['midi-sync', 'midi-sync'],
  ['looper', 'looper'],
  ['plateau', 'plateau'],
  ['efx-plateau', 'plateau'],
]) {
  test(`the built ${route} page serves its preview without JavaScript`, async () => {
    const html = await readFile(new URL(`.${patchPath(route)}index.html`, dist), 'utf8')
    const imagePath = `/patch-previews/${id}.png`
    assert(html.includes(`<meta property="og:url" content="${site}${patchPath(id)}"`))
    assert.match(html, /<meta property="og:title" content="[^"]+"/)
    assert.match(html, /<meta property="og:description" content="[^"]+"/)
    assert(html.includes(`<meta property="og:image" content="${site}${imagePath}"`))
    assert(html.includes('<meta name="twitter:card" content="summary_large_image"'))
    assert(html.includes(`<meta name="twitter:image" content="${site}${imagePath}"`))
    const file = await readFile(new URL(`.${imagePath}`, dist))
    const { format, width, height } = await sharp(file).metadata()
    assert.deepEqual({ format, width, height }, { format: 'png', width: 1200, height: 630 })
  })
}
