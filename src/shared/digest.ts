import { tagPrefix } from './tags.js'
import type { Page, PageElement } from './types.js'
import { groupInk, hashOf, type InkBlock } from './inkgroup.js'

/**
 * Die kompakte Textsicht einer Seite — das, was ein Sprachmodell als Erstes zu sehen bekommt.
 *
 * Der ganze Effizienzgedanke steckt hier: kein HTML, keine Strichkoordinaten, aber jedes Element
 * mit Kürzel, Position und Größe. Damit kann das Modell den Inhalt erfassen *und* gezielt
 * nachfragen — ein Bild der Seite (teuer) oder die Transkription eines Tintenblocks — statt
 * pauschal alles vorgesetzt zu bekommen.
 */

/** Kein DOM im Hauptprozess — reicht für unsere kleine erlaubte Tag-Menge (siehe util/sanitize.ts). */
export function stripHtml(html: string): string {
  return html
    // Tags (Aufgabe, Wichtig …) als Textmarke vor die Zeile, damit Assistent und Suche sie sehen.
    .replace(/<(div|p|li|h[1-3])\b[^>]*\sdata-tag="(\w+)"[^>]*>/gi, (_m, tag: string, id: string) => `<${tag}>${tagPrefix(id)}`)
    .replace(/<(script|style)[^>]*>[\s\S]*?<\/\1>/gi, ' ')
    .replace(/<\/(p|div|li|h1|h2|h3|tr)>/gi, '\n')
    .replace(/<br\s*\/?>/gi, '\n')
    .replace(/<[^>]+>/g, ' ')
    .replace(/&nbsp;/gi, ' ')
    .replace(/&amp;/gi, '&')
    .replace(/&lt;/gi, '<')
    .replace(/&gt;/gi, '>')
    .replace(/&quot;/gi, '"')
    .replace(/&#39;/gi, "'")
    .replace(/[ \t]+/g, ' ')
    .replace(/\n{3,}/g, '\n\n')
    .trim()
}

/** Kürzel-Vorsilbe je Elementart. Kurz, weil jedes Zeichen im Kontextfenster zählt. */
const PREFIX: Record<PageElement['kind'], string> = {
  text: 't',
  table: 'tb',
  shape: 's',
  image: 'img',
  pdf: 'pdf',
  file: 'f',
  audio: 'au'
}

export interface PageHandles {
  /** Kürzel („t1") → Element. */
  elements: Map<string, PageElement>
  /** Kürzel („ink1") → Tintenblock. */
  ink: Map<string, InkBlock>
  /** Element-ID (ULID) → Kürzel; für Meldungen zurück ans Modell. */
  handleOf: Map<string, string>
}

/**
 * Vergibt die Kürzel. Absichtlich **berechnet statt gespeichert**: dieselbe Seite ergibt immer
 * dieselben Kürzel, also kann das Modell ein „t2" aus einem früheren `read_page` später in einem
 * `edit_page` verwenden, ohne dass irgendwo eine Sitzungstabelle mitgeführt werden muss. Die
 * echten ULIDs bleiben dem Modell erspart — 26 Zeichen pro Element, die es ohnehin nur abtippen
 * (und dabei verwechseln) könnte.
 */
export function pageHandles(page: Page): PageHandles {
  const elements = new Map<string, PageElement>()
  const handleOf = new Map<string, string>()
  const counters: Record<string, number> = {}

  for (const el of readingOrder(page.elements)) {
    const prefix = PREFIX[el.kind]
    const n = (counters[prefix] = (counters[prefix] ?? 0) + 1)
    const handle = `${prefix}${n}`
    elements.set(handle, el)
    handleOf.set(el.id, handle)
  }

  const ink = new Map<string, InkBlock>()
  for (const block of groupInk(page.strokes)) ink.set(block.handle, block)

  return { elements, ink, handleOf }
}

/** Oben nach unten, dann links nach rechts — wie man die Seite liest. */
export function readingOrder(elements: PageElement[]): PageElement[] {
  return [...elements].sort((a, b) => a.y - b.y || a.x - b.x)
}

function round(n: number): number {
  return Math.round(n)
}

function tableLines(rows: string[][], limit: number): string[] {
  const out = rows
    .slice(0, limit)
    .map((row) => `  | ${row.map((cell) => stripHtml(cell).replace(/\n/g, ' ') || ' ').join(' | ')} |`)
  if (rows.length > limit) out.push(`  … ${rows.length - limit} weitere Zeilen`)
  return out
}

/** Ein Textblock darf nicht die ganze Seitenbeschreibung auffressen. */
const TEXT_LIMIT = 700
const TABLE_ROW_LIMIT = 12

function elementLine(handle: string, el: PageElement): string[] {
  const at = `@${round(el.x)},${round(el.y)}`
  switch (el.kind) {
    case 'text': {
      const text = stripHtml(el.html)
      const body = text.length > TEXT_LIMIT ? `${text.slice(0, TEXT_LIMIT)} … (gekürzt)` : text
      return [`[${handle} text ${at} w${round(el.w)}] ${body || '(leer)'}`]
    }
    case 'table':
      return [
        `[${handle} tabelle ${at} ${el.rows.length}×${el.colWidths.length}]`,
        ...tableLines(el.rows, TABLE_ROW_LIMIT)
      ]
    case 'shape':
      return [`[${handle} form ${el.shape} ${at} ${round(el.w)}×${round(el.h)} strich ${el.stroke}]`]
    case 'image':
      return [`[${handle} bild ${at} ${round(el.w)}×${round(el.h)} ${el.asset}]`]
    case 'pdf':
      return [`[${handle} pdf ${at} ${round(el.w)}×${round(el.h)} ${el.asset} S.${el.page}]`]
    case 'file':
      return [`[${handle} anlage ${at} „${el.name}"]`]
    case 'audio':
      return [`[${handle} aufnahme ${at} ${Math.round(el.duration)}s vom ${el.created.slice(0, 10)}]`]
  }
}

function inkLine(block: InkBlock, text: string | null): string {
  const [x0, y0, x1, y1] = block.bbox
  const where = `@${round(x0)},${round(y0)} ${round(x1 - x0)}×${round(y1 - y0)}`
  const head = `[${block.handle} tinte ${where} ${block.strokeIds.length} striche]`
  return text ? `${head} „${text}"` : `${head} (nicht transkribiert — read_ink oder view_page nutzen)`
}

/**
 * Kürzel → kurzer Fingerabdruck seines Inhalts, für die Frage „was hat sich seit vorhin geändert?".
 *
 * Das Panel merkt sich den Abdruck bei jeder Frage und schickt beim nächsten Mal die Unterschiede
 * mit. Dadurch weiss der Assistent bei „und jetzt?" von selbst, was dazugekommen ist, statt die
 * Seite erneut zu lesen und sie mit dem zu vergleichen, was er noch im Kopf hat.
 */
export function pageFingerprint(page: Page): Record<string, string> {
  const handles = pageHandles(page)
  const out: Record<string, string> = {}
  for (const [handle, el] of handles.elements) out[handle] = hashOf([JSON.stringify(el)])
  for (const [handle, block] of handles.ink) out[handle] = block.hash
  return out
}

export interface PageChanges {
  added: string[]
  changed: string[]
  removed: string[]
}

/** Vergleicht zwei Abdrücke. Leere Listen heissen: es hat sich nichts getan. */
export function diffFingerprints(
  before: Record<string, string>,
  after: Record<string, string>
): PageChanges {
  const added: string[] = []
  const changed: string[] = []
  for (const [handle, hash] of Object.entries(after)) {
    if (!(handle in before)) added.push(handle)
    else if (before[handle] !== hash) changed.push(handle)
  }
  const removed = Object.keys(before).filter((handle) => !(handle in after))
  return { added, changed, removed }
}

export interface DigestOptions {
  file: string
  /** „Notizbuch / Abschnitt" für die Einordnung; optional. */
  location?: string
  /** Transkriptionen je Tinten-Kürzel, soweit vorhanden. */
  inkText?: Map<string, string>
  /** Obergrenze für die ganze Beschreibung. */
  maxChars?: number
}

const DEFAULT_MAX = 6000

/** Baut die Beschreibung aus §1 des Plans. */
export function pageDigest(page: Page, opts: DigestOptions): string {
  const handles = pageHandles(page)
  const head = [
    `# ${page.title}${opts.location ? ` — ${opts.location}` : ''}`,
    `file: ${opts.file}   hintergrund: ${page.background}   ` +
      `${page.elements.length} elemente, ${page.strokes.length} striche`,
    ''
  ]

  // Elemente und Tintenblöcke gemeinsam in Lesereihenfolge — sonst stünde die Handschrift
  // gesammelt am Ende und das Modell könnte Randnotiz und zugehörigen Absatz nicht zuordnen.
  const rows: { y: number; x: number; lines: string[] }[] = []
  for (const [handle, el] of handles.elements) {
    rows.push({ y: el.y, x: el.x, lines: elementLine(handle, el) })
  }
  for (const block of handles.ink.values()) {
    rows.push({
      y: block.bbox[1],
      x: block.bbox[0],
      lines: [inkLine(block, opts.inkText?.get(block.handle) ?? null)]
    })
  }
  rows.sort((a, b) => a.y - b.y || a.x - b.x)

  const body: string[] = []
  const max = opts.maxChars ?? DEFAULT_MAX
  let used = head.join('\n').length
  let dropped = 0

  for (const row of rows) {
    const chunk = row.lines.join('\n')
    if (used + chunk.length > max) {
      dropped++
      continue
    }
    body.push(chunk)
    used += chunk.length + 1
  }
  if (dropped) body.push(`… ${dropped} weitere Elemente ausgelassen (Seite zu lang).`)
  if (!rows.length) body.push('(leere Seite)')

  // Zum Schluss ausdrücklich sagen, was hier *nicht* als Text steht. Ohne diese Zeile hält ein
  // Modell den Digest leicht für die ganze Seite und antwortet an einem Merkblatt vorbei, das
  // als Bild eingefügt ist.
  const blind: string[] = []
  for (const [handle, el] of handles.elements) {
    if (el.kind === 'image' || el.kind === 'pdf') blind.push(handle)
  }
  const unread = [...handles.ink.values()]
    .filter((block) => !opts.inkText?.get(block.handle))
    .map((block) => block.handle)
  if (blind.length || unread.length) {
    body.push('')
    body.push(
      'Nur als Bild vorhanden, Inhalt hier nicht enthalten: ' +
        [
          blind.length ? `${blind.join(', ')} → view_page mit region=${blind[0]}` : '',
          unread.length ? `${unread.join(', ')} → read_ink` : ''
        ]
          .filter(Boolean)
          .join('; ')
    )
  }

  return [...head, ...body].join('\n')
}
