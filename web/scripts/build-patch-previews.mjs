import { mkdir, readFile, writeFile } from 'node:fs/promises'
import { fileURLToPath } from 'node:url'
import { createElement } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import sharp from 'sharp'
import { patchCategoryIcons } from '../src/lib/patch-category-icons.ts'
import { patchPath } from '../src/lib/patch-paths.ts'

const site = 'https://l6-patches.stavis.me'
const siteName = 'Zoom L6 & L6max Firmware Mods'
const width = 1200
const height = 630
const dist = new URL('../dist/', import.meta.url)
const images = new URL('patch-previews/', dist)
const catalog = JSON.parse(await readFile(new URL('../src/generated/patch-catalog.json', import.meta.url), 'utf8'))
const app = await readFile(new URL('index.html', dist), 'utf8')
const logo = await sharp(fileURLToPath(new URL('favicon.svg', dist)), { density: 144 })
  .resize(52, 52).png().toBuffer()

const accents = new Map([
  ['audio', '#c8aaff'],
  ['display', '#8de0ff'],
  ['midi', '#ffd476'],
  ['effects', '#ffa6c6'],
])

// Pick frames that show the controls in use.
const demoFrames = new Map([
  ['knob-dialog.webp', 13],
  ['din-mixer-control.webp', 14],
  ['looper.gif', 17],
])

function escapeMarkup(text) {
  return text.replace(/[&<>"']/g, (character) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[character])
}

function pageHtml({ id, title, summary, demo_image: demo }) {
  const url = new URL(patchPath(id), site).href
  const image = new URL(`/patch-previews/${encodeURIComponent(id)}.png`, site).href
  const alt = demo ? `Demo of ${title}` : `Category icon for ${title}`
  const tags = [
    ['property', 'og:type', 'website'],
    ['property', 'og:site_name', siteName],
    ['property', 'og:url', url],
    ['property', 'og:title', title],
    ['property', 'og:description', summary],
    ['property', 'og:image', image],
    ['property', 'og:image:type', 'image/png'],
    ['property', 'og:image:width', String(width)],
    ['property', 'og:image:height', String(height)],
    ['property', 'og:image:alt', alt],
    ['name', 'twitter:card', 'summary_large_image'],
    ['name', 'twitter:title', title],
    ['name', 'twitter:description', summary],
    ['name', 'twitter:image', image],
    ['name', 'twitter:image:alt', alt],
  ].map(([attribute, key, value]) => `<meta ${attribute}="${key}" content="${escapeMarkup(value)}" />`)

  return app
    .replace(/<title>[^<]*<\/title>/, () => `<title>${escapeMarkup(`${title} | ${siteName}`)}</title>`)
    .replace(/<meta\s+name="description"[^>]*>/, () => `<meta name="description" content="${escapeMarkup(summary)}" />`)
    .replace('</head>', () => `  <link rel="canonical" href="${url}" />\n    ${tags.join('\n    ')}\n  </head>`)
}

function encoderRing(accent) {
  return `<g transform="translate(890 315)">
    <circle r="194" fill="none" stroke="${accent}" stroke-opacity=".25"/>
    <circle r="147" fill="#0a1418" stroke="${accent}" stroke-opacity=".58" stroke-width="2"/>
    <circle r="138" fill="url(#panel-light)" stroke="${accent}" stroke-opacity=".14"/>
  </g>`
}

async function writePreviewImage({ id, title, category, models, demo_image: demo }) {
  const accent = accents.get(category) ?? '#85e7ce'
  const art = demo
    ? await sharp(fileURLToPath(new URL(`../public/demos/${encodeURIComponent(demo)}`, import.meta.url)), {
      page: demoFrames.get(demo) ?? 0,
    }).resize(474, 386, { fit: 'inside' }).png().toBuffer({ resolveWithObject: true })
    : {
      data: Buffer.from(renderToStaticMarkup(createElement(patchCategoryIcons[category] ?? patchCategoryIcons.other, {
        size: 175, color: accent, strokeWidth: 1.65,
      }))),
      info: { width: 175, height: 175 },
    }
  const artX = Math.round(890 - art.info.width / 2)
  const artY = Math.round(315 - art.info.height / 2)
  const background = Buffer.from(`<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${height}">
    <defs>
      <radialGradient id="background" cx="1" cy="0" r="1.1">
        <stop stop-color="${accent}" stop-opacity=".23"/><stop offset="1" stop-color="${accent}" stop-opacity="0"/>
      </radialGradient>
      <linearGradient id="panel-light" x1="0" y1="0" x2="1" y2="1">
        <stop stop-color="${accent}" stop-opacity=".2"/><stop offset="1" stop-color="${accent}" stop-opacity=".02"/>
      </linearGradient>
      <pattern id="grid" width="24" height="24" patternUnits="userSpaceOnUse">
        <circle cx="12" cy="12" r="1.3" fill="${accent}" fill-opacity=".32"/>
      </pattern>
    </defs>
    <rect width="${width}" height="${height}" fill="#0b1519"/>
    <rect width="${width}" height="${height}" fill="url(#background)"/>
    <rect x="620" y="64" width="540" height="502" rx="36" fill="#0d191d"/>
    <rect x="620" y="64" width="540" height="502" rx="36" fill="url(#panel-light)" stroke="${accent}" stroke-opacity=".38" stroke-width="2"/>
    <rect x="636" y="80" width="508" height="470" rx="25" fill="url(#grid)"/>
    ${demo
      ? `<rect x="${artX - 14}" y="${artY - 14}" width="${art.info.width + 28}" height="${art.info.height + 28}"
          rx="22" fill="#070d10" stroke="${accent}" stroke-width="2" stroke-opacity=".6"/>`
      : encoderRing(accent)}
    <text x="130" y="108" fill="#e5f2ef" font-family="sans-serif" font-size="32" font-weight="bold">LiveTrak Firmware Mods</text>
  </svg>`)

  const { data: heading, info } = await sharp({ text: {
    text: `<span foreground="#f5f7f7">${escapeMarkup(title)}</span>`, font: 'sans-serif bold 66', width: 530, rgba: true,
    spacing: 3,
  } }).png().toBuffer({ resolveWithObject: true })
  const compatibility = await sharp({ text: {
    text: `<span foreground="${accent}">Zoom ${escapeMarkup(models.join(' · '))}</span>`, font: 'sans-serif bold 33', rgba: true,
  } }).png().toBuffer()
  const titleY = Math.round(332 - (info.height + 66) / 2)

  await sharp(background).composite([
    { input: logo, left: 64, top: 71 },
    { input: heading, left: 64, top: titleY },
    { input: compatibility, left: 67, top: titleY + info.height + 36 },
    { input: art.data, left: artX, top: artY },
  ]).png().toFile(fileURLToPath(new URL(`${encodeURIComponent(id)}.png`, images)))
}

async function writePreviewPage(route, preview) {
  const directory = new URL(`.${patchPath(route)}`, dist)
  await mkdir(directory, { recursive: true })
  await writeFile(new URL('index.html', directory), pageHtml(preview))
}

await mkdir(images, { recursive: true })
for (const patch of catalog.packages) {
  const previews = patch.effects?.length
    ? patch.effects.map((effect) => ({ ...patch, id: effect.id, title: effect.title }))
    : [{ ...patch, id: patch.name }]
  for (const preview of previews) {
    await writePreviewImage(preview)
    await writePreviewPage(preview.id, preview)
  }
  // The app opens the first effect when a link uses its package ID.
  if (patch.name !== previews[0].id) await writePreviewPage(patch.name, previews[0])
}
