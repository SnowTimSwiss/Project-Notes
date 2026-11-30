import type { Page, PageElement, Stroke } from '@shared/types.js'
import { renderToStaticMarkup } from 'react-dom/server'
import { strokeOutline } from './ink.js'
import { geometry } from '../components/ShapeBlock.js'
import { elementBox } from '@shared/elements.js'
import { loadPdfDoc } from '../util/pdfdoc.js'
import { sanitizeHtml } from '../util/sanitize.js'

/**
 * Rastert eine Seite (oder einen Ausschnitt) zu einem PNG, damit ein Vision-Modell Layout,
 * Formen, Skizzen und Handschrift *sehen* kann — alles, was sich nicht in den Textabriss aus
 * shared/digest.ts pressen lässt.
 *
 * Weg: die Seite als SVG zusammenbauen, das SVG als data:-URL in ein <img> laden und auf eine
 * Canvas zeichnen. Damit fällt die ganze Textsatz-Arbeit an den Browser zurück (Textblöcke und
 * Tabellen stecken als echtes HTML in einem <foreignObject>), statt dass hier ein halbgarer
 * Zeilenumbruch nachgebaut werden müsste. Kein zusätzliches Paket, kein zweites Fenster.
 *
 * Zwei Fallstricke, die die Bauweise erklären:
 * - Ein SVG, das als Bild geladen wird, darf **nichts** nachladen. Bilder und PDF-Seiten müssen
 *   deshalb vorher zu data:-URLs werden, und Schriften müssen Systemschriften sein.
 * - Aus demselben Grund wird kein Stylesheet geerbt: die paar nötigen Regeln stehen inline.
 */

/** Längste Kante des Ergebnisses. Mehr bringt kein Vision-Modell weiter, kostet aber Token. */
const MAX_EDGE = 1024
const PADDING = 24

export interface RasterOptions {
  /** Ausschnitt in Seitenkoordinaten; ohne Angabe der belegte Bereich der ganzen Seite. */
  region?: [number, number, number, number]
  /** Nur Tinte zeichnen, ohne Elemente — für die Transkription einzelner Handschriftblöcke. */
  inkOnly?: boolean
  maxEdge?: number
}

/**
 * Ein SVG, das als Bild geladen wird, parst Chromium als **XML** — nicht als HTML. Das Markup
 * aus den Textblöcken muss deshalb wohlgeformt sein: `<br>` ohne Schrägstrich oder ein `&nbsp;`
 * (in XML keine bekannte Entität) machen das gesamte SVG ungültig, und statt eines Bildes gäbe
 * es nur onerror. contentEditable erzeugt beides laufend.
 *
 * Also einmal durch den DOM-Parser und per XMLSerializer wieder heraus: der schliesst Tags und
 * löst Entitäten in echte Zeichen auf. Der Sanitizer läuft davor, wie überall sonst auch.
 */
const xml = new XMLSerializer()

function sanitizedXhtml(html: string, className: string): string {
  const doc = document.implementation.createHTMLDocument('')
  const host = doc.createElement('div')
  host.setAttribute('class', className)
  host.innerHTML = sanitizeHtml(html)
  return xml.serializeToString(host)
}

function escapeXml(text: string): string {
  return text
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
}

/** Der belegte Bereich der Seite — Elemente und Tinte zusammen. */
export function contentBounds(page: Page): [number, number, number, number] {
  let box: [number, number, number, number] | null = null
  const add = (x0: number, y0: number, x1: number, y1: number): void => {
    box = box
      ? [Math.min(box[0], x0), Math.min(box[1], y0), Math.max(box[2], x1), Math.max(box[3], y1)]
      : [x0, y0, x1, y1]
  }
  for (const el of page.elements) {
    const size = elementBox(el)
    // elementBox() schätzt Textblöcke pauschal auf 60px hoch — das reicht fürs Lasso, würde hier
    // aber einen langen Absatz unten abschneiden. Deshalb die echte Höhe messen.
    const height =
      el.kind === 'text' ? Math.max(size.h, textHeight(el.html, el.w)) : size.h
    add(el.x, el.y, el.x + size.w, el.y + height)
  }
  for (const s of page.strokes) add(s.bbox[0], s.bbox[1], s.bbox[2], s.bbox[3])
  return box ?? [0, 0, 800, 600]
}

/** Zeilenhöhe 28px und rund 8px pro Zeichen — dieselben Masse wie .text-block-body. */
function estimateTextHeight(html: string, width: number): number {
  const chars = html.replace(/<[^>]+>/g, ' ').replace(/\s+/g, ' ').trim().length
  const perLine = Math.max(10, Math.floor(width / 8))
  return Math.ceil(chars / perLine) * 28 + 28
}

let measureHost: HTMLDivElement | null = null

/**
 * Echte Höhe eines Textblocks: einmal unsichtbar im Dokument setzen und messen. Die Schätzung
 * oben lag bei Überschriften, Listen und kurzen Zeilen oft deutlich daneben, und dann fehlte im
 * PDF unten ein Stück Text. Fällt auf die Schätzung zurück, wenn es kein Dokument gibt.
 */
function textHeight(html: string, width: number): number {
  const estimate = estimateTextHeight(html, width)
  if (typeof document === 'undefined' || !document.body) return estimate
  if (!measureHost) {
    measureHost = document.createElement('div')
    measureHost.setAttribute('aria-hidden', 'true')
    measureHost.style.cssText = 'position:absolute;left:-100000px;top:0;visibility:hidden;pointer-events:none'
    document.body.appendChild(measureHost)
  }
  const body = document.createElement('div')
  body.className = 'text-block-body'
  body.style.width = `${width}px`
  body.style.boxSizing = 'border-box'
  body.innerHTML = sanitizeHtml(html)
  measureHost.appendChild(body)
  const measured = body.scrollHeight
  body.remove()
  // Etwas Luft: die Schrift im Bild (Systemschrift) läuft nicht exakt so breit wie in der App.
  return measured > 0 ? Math.ceil(measured * 1.1) + 14 : estimate
}

/**
 * Zeichen, die in XML verboten sind (z. B. \v aus eingefügtem Word-Text). Ein einziges davon
 * macht das ganze SVG ungültig, und die Seite liess sich dann gar nicht rastern.
 */
// eslint-disable-next-line no-control-regex
const XML_INVALID = /[\u0000-\u0008\u000B\u000C\u000E-\u001F\uFFFE\uFFFF]|[\uD800-\uDBFF](?![\uDC00-\uDFFF])|(?<![\uD800-\uDBFF])[\uDC00-\uDFFF]/g

/* ---------- Bausteine ---------- */

function pathFromOutline(outline: number[][]): string {
  if (!outline.length) return ''
  const parts = [`M${outline[0][0].toFixed(1)},${outline[0][1].toFixed(1)}`]
  for (let i = 1; i < outline.length; i++) {
    parts.push(`L${outline[i][0].toFixed(1)},${outline[i][1].toFixed(1)}`)
  }
  return `${parts.join('')}Z`
}

function strokeSvg(stroke: Stroke): string {
  // Der Umriss wird in Seitenkoordinaten gebildet (zoom 1); skaliert wird später einmal für das
  // ganze Bild, damit die Strichbreite im selben Verhältnis bleibt wie auf dem Bildschirm.
  const d = pathFromOutline(strokeOutline(stroke, { tx: 0, ty: 0, zoom: 1 }))
  if (!d) return ''
  const highlighter = stroke.tool === 'highlighter'
  return `<path d="${d}" fill="${escapeXml(stroke.color)}"${
    highlighter ? ' opacity="0.38" style="mix-blend-mode:multiply"' : ''
  }/>`
}

function shapeSvg(el: Extract<PageElement, { kind: 'shape' }>): string {
  // Dieselbe geometry() wie ShapeBlock auf dem Bildschirm, nur nach SVG-Text serialisiert statt
  // von React gerendert — so kann die Form hier gar nicht anders aussehen als dort.
  const inner = renderToStaticMarkup(
    <g
      fill={el.fill ?? 'none'}
      stroke={el.stroke}
      strokeWidth={el.strokeWidth}
      strokeLinecap="round"
      strokeLinejoin="round"
    >
      {geometry(el.shape, el.w, el.h, el.strokeWidth / 2, el.flipX, el.flipY)}
    </g>
  )
  return `<g transform="translate(${el.x},${el.y})">${inner}</g>`
}

/** Die Regeln aus styles.css, die für die Darstellung von Text und Tabellen zählen. */
const INLINE_CSS = `
.b{font-family:system-ui,-apple-system,sans-serif;font-size:16px;line-height:28px;color:#201e1d;
   padding:2px 5px;word-wrap:break-word;overflow-wrap:break-word}
.b h1{font-size:26px;line-height:1.2;margin:0 0 4px}
.b h2{font-size:21px;line-height:1.2;margin:0 0 4px}
.b h3{font-size:18px;line-height:1.2;margin:0 0 4px}
.b ul,.b ol{margin:0;padding-left:22px}
[data-tag]{position:relative;padding-left:26px}
[data-tag]::before{content:'';position:absolute;left:4px;top:6px;width:15px;height:15px;box-sizing:border-box;
  border-radius:4px;color:#fff;font-size:11px;font-weight:700;line-height:15px;text-align:center}
[data-tag='todo']::before{border:2px solid #2563eb;background:#fff}
[data-tag='done']::before{content:'✓';background:#16a34a}
[data-tag='done']{color:#8a8785;text-decoration:line-through}
[data-tag='important']::before{content:'★';background:#d97706}
[data-tag='question']::before{content:'?';background:#0891b2;border-radius:50%}
[data-tag='idea']::before{content:'✦';background:#7c3aed}
[data-tag='definition']::before{content:'=';background:#db2777}
table{border-collapse:collapse;font-family:system-ui,sans-serif;font-size:14px;background:#fff}
td{border:1px solid #6b6867;padding:4px 7px;vertical-align:top}
`

function textSvg(el: Extract<PageElement, { kind: 'text' }>): string {
  // Die Höhe steht nirgends im Modell (Text wächst mit dem Inhalt). Grosszügig ansetzen ist
  // gefahrlos: ist der Text kürzer, bleibt der Rest des Kastens schlicht durchsichtig.
  const height = 4000
  return (
    `<foreignObject x="${el.x}" y="${el.y}" width="${el.w}" height="${height}">` +
    sanitizedXhtml(el.html, 'b') +
    `</foreignObject>`
  )
}

function tableSvg(el: Extract<PageElement, { kind: 'table' }>): string {
  const width = el.colWidths.reduce((a, b) => a + b, 0)
  // Als DOM gebaut, nicht als Zeichenkette: sanitizeHtml() kennt keine Tabellen-Tags (es ist für
  // den Inhalt *einer* Zelle gedacht) und würde ein fertig zusammengesetztes <table> auseinander-
  // nehmen. Also Gerüst selbst erzeugen und nur die Zellen durch den Sanitizer schicken.
  const doc = document.implementation.createHTMLDocument('')
  const table = doc.createElement('table')
  table.setAttribute('style', `width:${width}px`)
  for (const row of el.rows) {
    const tr = doc.createElement('tr')
    row.forEach((cell, i) => {
      const td = doc.createElement('td')
      td.setAttribute('style', `width:${el.colWidths[i] ?? 120}px`)
      td.innerHTML = sanitizeHtml(cell)
      tr.appendChild(td)
    })
    table.appendChild(tr)
  }
  return (
    `<foreignObject x="${el.x}" y="${el.y}" width="${width + 4}" height="${el.rows.length * 60 + 40}">` +
    xml.serializeToString(table) +
    `</foreignObject>`
  )
}

function placeholderSvg(el: PageElement, label: string): string {
  const size = elementBox(el)
  return (
    `<g transform="translate(${el.x},${el.y})">` +
    `<rect width="${size.w}" height="${size.h}" fill="#f2f1f0" stroke="#9a9694" stroke-dasharray="4 3"/>` +
    `<text x="8" y="22" font-family="system-ui,sans-serif" font-size="13" fill="#56534f">` +
    `${escapeXml(label)}</text></g>`
  )
}

/* ---------- Anlagen als data:-URL ---------- */

function toBase64(bytes: Uint8Array): string {
  // In Blöcken, weil String.fromCharCode(...) mit einem grossen Array den Stack sprengt.
  let binary = ''
  const chunk = 0x8000
  for (let i = 0; i < bytes.length; i += chunk) {
    binary += String.fromCharCode(...bytes.subarray(i, i + chunk))
  }
  return btoa(binary)
}

const IMAGE_TYPES: Record<string, string> = {
  png: 'image/png',
  jpg: 'image/jpeg',
  jpeg: 'image/jpeg',
  gif: 'image/gif',
  webp: 'image/webp',
  svg: 'image/svg+xml'
}

async function imageHref(sectionPath: string, asset: string): Promise<string | null> {
  const ext = asset.slice(asset.lastIndexOf('.') + 1).toLowerCase()
  const type = IMAGE_TYPES[ext]
  if (!type) return null
  try {
    const bytes = await window.notes.readAsset(sectionPath, asset)
    return `data:${type};base64,${toBase64(bytes)}`
  } catch {
    return null
  }
}

async function pdfHref(
  sectionPath: string,
  asset: string,
  pageNo: number,
  width: number
): Promise<string | null> {
  try {
    const doc = await loadPdfDoc(sectionPath, asset)
    const pdfPage = await doc.getPage(pageNo)
    const base = pdfPage.getViewport({ scale: 1 })
    // Nur so fein rastern, wie das Bild am Ende breit wird — eine A4-Seite in voller Auflösung
    // in eine data:-URL zu giessen, die dann auf 300 px skaliert wird, ist reine Verschwendung.
    const viewport = pdfPage.getViewport({ scale: Math.min(2, Math.max(0.4, width / base.width)) })
    const canvas = document.createElement('canvas')
    canvas.width = Math.ceil(viewport.width)
    canvas.height = Math.ceil(viewport.height)
    const ctx = canvas.getContext('2d')
    if (!ctx) return null
    ctx.fillStyle = '#ffffff'
    ctx.fillRect(0, 0, canvas.width, canvas.height)
    await pdfPage.render({ canvas, canvasContext: ctx, viewport }).promise
    return canvas.toDataURL('image/png')
  } catch {
    return null
  }
}

/* ---------- Zusammenbau ---------- */

/** Alle Bausteine der Seite als SVG-Markup in Seitenkoordinaten. `scale` nur für PDF-Auflösung. */
async function pageParts(
  page: Page,
  sectionPath: string | null,
  inkOnly: boolean,
  scale: number
): Promise<string> {
  const parts: string[] = []

  if (!inkOnly) {
    // In z-Reihenfolge, damit Überlappungen stimmen wie auf dem Bildschirm.
    for (const el of [...page.elements].sort((a, b) => a.z - b.z)) {
      switch (el.kind) {
        case 'text':
          parts.push(textSvg(el))
          break
        case 'table':
          parts.push(tableSvg(el))
          break
        case 'shape':
          parts.push(shapeSvg(el))
          break
        case 'image': {
          const href = sectionPath ? await imageHref(sectionPath, el.asset) : null
          parts.push(
            href
              ? `<image x="${el.x}" y="${el.y}" width="${el.w}" height="${el.h}" href="${href}"/>`
              : placeholderSvg(el, `Bild: ${el.asset}`)
          )
          break
        }
        case 'pdf': {
          const href = sectionPath
            ? await pdfHref(sectionPath, el.asset, el.page, el.w * scale)
            : null
          parts.push(
            href
              ? `<image x="${el.x}" y="${el.y}" width="${el.w}" height="${el.h}" href="${href}"/>`
              : placeholderSvg(el, `PDF ${el.asset} S.${el.page}`)
          )
          break
        }
        case 'file':
          parts.push(placeholderSvg(el, `Anlage: ${el.name}`))
          break
        case 'audio':
          parts.push(placeholderSvg(el, `Aufnahme ${Math.round(el.duration)}s`))
          break
      }
    }
  }

  // Tinte immer zuoberst — so, wie sie auch auf dem Bildschirm über allem liegt.
  for (const stroke of page.strokes) parts.push(strokeSvg(stroke))
  return parts.join('').replace(XML_INVALID, '')
}

function svgDocument(
  body: string,
  view: [number, number, number, number],
  outW: number,
  outH: number
): string {
  const [x, y, w, h] = view
  return (
    `<svg xmlns="http://www.w3.org/2000/svg" width="${outW}" height="${outH}" ` +
    `viewBox="${x} ${y} ${w} ${h}">` +
    `<style>${INLINE_CSS}</style>` +
    `<rect x="${x}" y="${y}" width="${w}" height="${h}" fill="#ffffff"/>` +
    body +
    `</svg>`
  )
}

/** Ein Bild der ganzen Seite (bzw. des Ausschnitts), als Base64-PNG ohne data:-Präfix. */
export async function rasterizePage(
  page: Page,
  sectionPath: string | null,
  opts: RasterOptions = {}
): Promise<string> {
  const region = opts.region ?? contentBounds(page)
  const x0 = region[0] - PADDING
  const y0 = region[1] - PADDING
  const w = Math.max(1, region[2] - region[0] + PADDING * 2)
  const h = Math.max(1, region[3] - region[1] + PADDING * 2)

  const scale = Math.min(1.5, (opts.maxEdge ?? MAX_EDGE) / Math.max(w, h))
  const outW = Math.max(1, Math.round(w * scale))
  const outH = Math.max(1, Math.round(h * scale))

  const body = await pageParts(page, sectionPath, !!opts.inkOnly, scale)
  return rasterizeSvg(svgDocument(body, [x0, y0, w, h], outW, outH), outW, outH)
}

/**
 * Die Seite für den Druck: in voller Breite und in Blätter im Seitenverhältnis von A4 geschnitten.
 * Vorher wurde die ganze Seite in ein einziges Bild mit höchstens 2400 px Kantenlänge gestaucht,
 * und eine lange Seite war im PDF dann nicht mehr lesbar.
 * Liefert ein Base64-PNG (ohne data:-Präfix) pro Blatt.
 */
export async function rasterizeSheets(
  page: Page,
  sectionPath: string | null,
  opts: { widthPx?: number; aspect?: number } = {}
): Promise<string[]> {
  const region = contentBounds(page)
  // Mindestens so breit wie ein Blatt, damit wenig Inhalt nicht auf A4-Breite aufgeblasen wird.
  const minWidth = 800
  const x0 = region[0] - PADDING
  const y0 = region[1] - PADDING
  const w = Math.max(minWidth, region[2] - region[0] + PADDING * 2)
  const h = Math.max(1, region[3] - region[1] + PADDING * 2)

  // 1600 px auf A4-Breite sind gut 190 dpi — scharf genug für Text und Handschrift.
  const scale = Math.min(2, (opts.widthPx ?? 1600) / w)
  const sheetH = w * (opts.aspect ?? Math.SQRT2)
  const body = await pageParts(page, sectionPath, false, scale)

  const sheets: string[] = []
  for (let top = 0; top < h; top += sheetH) {
    const sliceH = Math.min(sheetH, h - top)
    const outW = Math.max(1, Math.round(w * scale))
    const outH = Math.max(1, Math.round(sliceH * scale))
    sheets.push(await rasterizeSvg(svgDocument(body, [x0, y0 + top, w, sliceH], outW, outH), outW, outH))
    // Dem Fenster zwischendurch Luft lassen.
    await new Promise((r) => setTimeout(r, 0))
  }
  return sheets
}

/**
 * Eine lange Seite für ein Vision-Modell: statt sie als Ganzes auf 1024 px zu stauchen (dann ist
 * Handschrift nicht mehr lesbar), in waagrechte Bänder geschnitten, je ein Bild. Höchstens
 * `maxTiles`; reicht das nicht, werden die Bänder höher. Eine nicht besonders lange Seite bleibt
 * ein Bild. Liefert Ausschnitt (Seitenkoordinaten) und Base64-PNG je Band.
 */
export async function rasterizeTiles(
  page: Page,
  sectionPath: string | null,
  opts: { maxEdge?: number; maxTiles?: number } = {}
): Promise<{ region: [number, number, number, number]; png: string }[]> {
  const [x0, y0, x1, y1] = contentBounds(page)
  const w = Math.max(1, x1 - x0)
  const h = Math.max(1, y1 - y0)
  const maxTiles = opts.maxTiles ?? 4
  // Bänder etwa im Hochformat (1 : 1.3); kurze Seiten bleiben ein Bild.
  const count = Math.min(maxTiles, Math.max(1, Math.ceil(h / (w * 1.3))))
  const band = h / count
  const out: { region: [number, number, number, number]; png: string }[] = []
  for (let i = 0; i < count; i++) {
    const region: [number, number, number, number] = [
      Math.round(x0),
      Math.round(y0 + i * band),
      Math.round(x1),
      Math.round(y0 + (i + 1) * band)
    ]
    out.push({ region, png: await rasterizePage(page, sectionPath, { region, maxEdge: opts.maxEdge }) })
  }
  return out
}

/** SVG → PNG über ein <img>. Base64 statt encodeURIComponent: Umlaute und „#" im Markup. */
function rasterizeSvg(svg: string, width: number, height: number): Promise<string> {
  return new Promise((resolve, reject) => {
    const url = `data:image/svg+xml;base64,${toBase64(new TextEncoder().encode(svg))}`
    const img = new Image()
    img.onload = () => {
      const canvas = document.createElement('canvas')
      canvas.width = width
      canvas.height = height
      const ctx = canvas.getContext('2d')
      if (!ctx) {
        reject(new Error('Kein 2D-Kontext für das Rastern verfügbar.'))
        return
      }
      ctx.fillStyle = '#ffffff'
      ctx.fillRect(0, 0, width, height)
      ctx.drawImage(img, 0, 0, width, height)
      resolve(canvas.toDataURL('image/png').split(',')[1] ?? '')
    }
    img.onerror = () =>
      reject(new Error('Die Seite liess sich nicht rastern (ungültiges SVG).'))
    img.src = url
  })
}
