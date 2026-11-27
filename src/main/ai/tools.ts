import { shell } from 'electron'
import { PAGE_SUFFIX, type Page, type PageElement } from '../../shared/types.js'
import { pageDigest, pageHandles, stripHtml } from '../../shared/digest.js'
import { elementBox } from '../../shared/elements.js'
import { flattenSections } from '../../shared/tree.js'
import * as vault from '../vault.js'
import { searchVault } from '../search.js'
import { listTags, retagOps } from '../tags.js'
import { tagPrefix, type TagEntry } from '../../shared/tags.js'
import { cachedTranscripts, ensureTranscripts } from './ink.js'
import { buildOps } from './ops.js'
import { record } from './journal.js'
import { readZip, writeZip } from './office/zip.js'
import {
  appendParagraphs,
  appendRow,
  officeKind,
  officeReplace,
  officeSuggest,
  officeText,
  type Replacement
} from './office/text.js'
import { applyOps, type Op } from '../../shared/ops.js'
import type { ChatImage, ToolSpec } from './providers/types.js'

/**
 * Die Werkzeuge, die das Modell aufrufen darf.
 *
 * Absichtlich als Treppe von billig nach teuer gebaut: `search_notes` und `list_pages` kosten
 * fast nichts, `read_page` liefert eine kompakte Textsicht, und erst `view_page` erzeugt ein
 * echtes Bild. So entscheidet das Modell selbst, wie tief es gehen muss, statt bei jeder Frage
 * die ganze Seite als Bild vorgesetzt zu bekommen.
 */

export interface ToolResult {
  text: string
  /** Bilder, die als Modelleingabe mitgehen (nur von view_page). */
  images?: ChatImage[]
}

export interface ToolContext {
  /**
   * Ruft etwas im Renderer auf. Nötig für alles, was ein DOM oder Canvas braucht (Rastern) und
   * für Änderungen an der *gerade offenen* Seite, die über den Store laufen müssen, damit Undo
   * und Anzeige stimmen.
   */
  invokeRenderer<T>(kind: string, payload: Record<string, unknown>): Promise<T>
  signal: AbortSignal
}

export interface Tool {
  spec: ToolSpec
  /** Kurzer Text fürs Panel: „liest Ableitungen". */
  describe(args: Record<string, unknown>): string
  run(args: Record<string, unknown>, ctx: ToolContext): Promise<ToolResult>
}

/* ---------- Argumente ---------- */

function str(args: Record<string, unknown>, key: string): string {
  const v = args[key]
  if (typeof v !== 'string' || !v.trim()) throw new Error(`Argument „${key}" fehlt.`)
  return v.trim()
}

function optStr(args: Record<string, unknown>, key: string): string | undefined {
  const v = args[key]
  return typeof v === 'string' && v.trim() ? v.trim() : undefined
}

function optNum(args: Record<string, unknown>, key: string): number | undefined {
  const v = args[key]
  if (typeof v === 'number' && Number.isFinite(v)) return v
  if (typeof v === 'string' && v.trim() && Number.isFinite(Number(v))) return Number(v)
  return undefined
}

/** Dateipfad einer Seite aus dem, was das Modell geschrieben hat — die Endung darf es vergessen. */
function pageFile(args: Record<string, unknown>, key = 'file'): string {
  const raw = str(args, key)
  return raw.endsWith(PAGE_SUFFIX) ? raw : `${raw}${PAGE_SUFFIX}`
}

/** „Notizbuch / Abschnitt" direkt aus dem Pfad — spart das Einlesen des ganzen Baums. */
export function locationOf(file: string): string {
  const parts = file.split('/').slice(0, -1)
  return parts.join(' / ')
}


/* ---------- Orte im Vault ---------- */

/**
 * Alle echten Abschnittspfade. Wichtig, weil eine Seite, die direkt in einem Notizbuch-Ordner
 * landet, im Fenster **unsichtbar** bleibt: readTree() sammelt Seiten nur innerhalb von
 * Abschnitten. Ohne diese Prüfung legt das Modell fleissig Seiten an, die niemand je sieht.
 */
async function sectionPaths(): Promise<string[]> {
  const tree = await vault.readTree()
  return tree.notebooks.flatMap((nb) =>
    flattenSections(nb.sections).map(({ section }) => section.path)
  )
}

/** Prüft einen Abschnittspfad und erklärt im Fehlerfall, was stattdessen möglich wäre. */
async function requireSection(raw: string): Promise<string> {
  const known = await sectionPaths()
  if (known.includes(raw)) return raw

  // Häufigster Fall: das Modell nennt das Notizbuch statt eines Abschnitts darin.
  const inside = known.filter((p) => p.startsWith(`${raw}/`))
  if (inside.length) {
    throw new Error(
      `„${raw}" ist ein Notizbuch, kein Abschnitt — eine Seite dort wäre im Fenster unsichtbar. ` +
        `Abschnitte darin: ${inside.join(', ')}. Oder lege mit create_section einen neuen an.`
    )
  }
  throw new Error(
    `„${raw}" ist kein Abschnitt. Bekannt sind: ${known.join(', ') || '(keiner)'}. ` +
      'Neue legst du mit create_section an, ein neues Notizbuch mit create_notebook.'
  )
}

function elementOf(page: Page, handle: string): PageElement {
  const el = pageHandles(page).elements.get(handle)
  if (!el) {
    throw new Error(
      `Kein Element „${handle}" auf dieser Seite. read_page zeigt die gültigen Kürzel.`
    )
  }
  return el
}

function sectionOf(file: string): string {
  return file.split('/').slice(0, -1).join('/')
}

/** Anlagen, die sich sinnvoll als Text lesen und schreiben lassen. */
const TEXT_EXT = [
  'txt', 'md', 'markdown', 'csv', 'tsv', 'json', 'log', 'xml', 'yml', 'yaml', 'tex', 'srt',
  'ts', 'tsx', 'js', 'jsx', 'py', 'java', 'c', 'h', 'cpp', 'css', 'html', 'sh', 'ini', 'conf'
]

function extOf(name: string): string {
  return name.split('.').pop()?.toLowerCase() ?? ''
}

/* ---------- Lesen ---------- */

interface EditorContext {
  file: string | null
  title: string | null
  tool: string
  zoom: number
  visible: [number, number, number, number] | null
  selection: string[]
  selectedStrokes: number
  editing: string | null
}

const readContext: Tool = {
  spec: {
    name: 'read_context',
    description:
      'Sagt dir, was der Benutzer gerade vor sich hat: welche Seite offen ist, welchen ' +
      'Ausschnitt der Seite er sieht, was er ausgewählt hat und welches Werkzeug aktiv ist. ' +
      'Nimm es, wenn die Frage sich auf „hier", „das da", „was ich sehe" oder „das Ausgewählte" ' +
      'bezieht — sonst rätst du, welche Stelle gemeint ist.',
    parameters: { type: 'object', properties: {} }
  },
  describe: () => 'sieht nach, wo du gerade bist',
  async run(_args, ctx) {
    const info = await ctx.invokeRenderer<EditorContext>('context', {})
    if (!info.file) return { text: 'Gerade ist keine Seite geöffnet.' }

    const lines = [
      `offen: ${info.file}  („${info.title ?? ''}", ${locationOf(info.file)})`,
      `werkzeug: ${info.tool}   zoom: ${Math.round(info.zoom * 100)} %`
    ]
    if (info.visible) {
      const [x0, y0, x1, y1] = info.visible
      lines.push(
        `sichtbarer Ausschnitt: ${x0},${y0},${x1},${y1} — genau so an view_page als region ` +
          `übergebbar, um zu sehen, was er sieht.`
      )
    }
    if (info.selection.length || info.selectedStrokes) {
      lines.push(
        `ausgewählt: ${[
          info.selection.join(', '),
          info.selectedStrokes ? `${info.selectedStrokes} Striche` : ''
        ]
          .filter(Boolean)
          .join(' + ')}`
      )
    } else {
      lines.push('ausgewählt: nichts')
    }
    if (info.editing) lines.push(`schreibt gerade in: ${info.editing}`)
    return { text: lines.join('\n') }
  }
}

const searchNotes: Tool = {
  spec: {
    name: 'search_notes',
    description:
      'Durchsucht alle Notizen (Titel und Text, inklusive transkribierter Handschrift). Mehrere ' +
      'Wörter in beliebiger Reihenfolge, Umlaute und kleine Tippfehler werden toleriert, die ' +
      'besten Treffer kommen zuerst. Erster Anlaufpunkt, wenn unklar ist, wo etwas steht. ' +
      'Findet es nichts, versuch es mit einem anderen Wort (Synonym, Oberbegriff).',
    parameters: {
      type: 'object',
      properties: {
        query: { type: 'string', description: 'Suchwörter.' },
        scope: { type: 'string', description: 'Optional: nur in diesem Notizbuch/Abschnitt (Pfad-Anfang).' },
        limit: { type: 'number', description: 'Höchstzahl an Treffern, Standard 10.' }
      },
      required: ['query']
    }
  },
  describe: (args) => `sucht nach „${optStr(args, 'query') ?? ''}"`,
  async run(args) {
    const query = str(args, 'query')
    const limit = Math.min(optNum(args, 'limit') ?? 10, 25)
    const hits = await searchVault(query, { scope: optStr(args, 'scope'), limit })
    if (!hits.length) return { text: `Keine Treffer für „${query}".` }
    return {
      text: hits
        .map(
          (h) =>
            `- ${h.file}\n  ${h.notebook} / ${h.section} — „${h.title}"` +
            (h.snippet ? `\n  …${h.snippet}…` : '')
        )
        .join('\n')
    }
  }
}

const listPages: Tool = {
  spec: {
    name: 'list_pages',
    description:
      'Listet Notizbücher, Abschnitte und Seiten auf. Ohne Argument den ganzen Baum, mit ' +
      '`section` nur diesen Abschnitt. Nützlich, um sich zu orientieren, bevor man Seiten liest.',
    parameters: {
      type: 'object',
      properties: {
        section: { type: 'string', description: 'Pfad eines Abschnitts, z. B. "Mathe/Analysis".' }
      }
    }
  },
  describe: (args) => {
    const section = optStr(args, 'section')
    return section ? `listet „${section}" auf` : 'sieht sich den Notizbuch-Baum an'
  },
  async run(args) {
    const tree = await vault.readTree()
    const filter = optStr(args, 'section')
    const lines: string[] = []

    for (const nb of tree.notebooks) {
      const sections = flattenSections(nb.sections).filter(
        ({ section }) => !filter || section.path === filter || section.path.startsWith(`${filter}/`)
      )
      if (filter && !sections.length) continue
      if (!filter) lines.push(`# ${nb.name}  (Speicherort „${nb.spaceName}“, ${nb.path})`)

      for (const { section, trail } of sections) {
        lines.push(`## ${trail}  (${section.path})  — ${section.pages.length} Seiten`)
        for (const page of section.pages) lines.push(`   ${page.file}`)
      }
    }
    if (!lines.length) return { text: filter ? `Abschnitt „${filter}" nicht gefunden.` : 'Vault ist leer.' }
    return { text: lines.join('\n') }
  }
}

const readPage: Tool = {
  spec: {
    name: 'read_page',
    description:
      'Liest eine Seite als kompakte Textübersicht: alle Elemente mit Kürzel (t1, tb2, s3 …), ' +
      'Position und Inhalt, dazu die Tintenblöcke (ink1, ink2 …). Die Kürzel sind stabil und ' +
      'werden für edit_page, read_ink und view_page gebraucht. Handschrift steht hier nur, ' +
      'soweit sie schon transkribiert wurde — sonst read_ink oder view_page nutzen.',
    parameters: {
      type: 'object',
      properties: {
        file: { type: 'string', description: 'Pfad der Seite, z. B. "Mathe/Analysis/Ableitungen.page.json".' }
      },
      required: ['file']
    }
  },
  describe: (args) => `liest „${(optStr(args, 'file') ?? '').split('/').pop()}"`,
  async run(args) {
    const file = pageFile(args)
    const loaded = await vault.readPage(file)
    // Nur der Cache, kein Modellaufruf: read_page soll billig bleiben. Fehlt eine Transkription,
    // steht das in der Ausgabe und das Modell kann read_ink nachschieben.
    const inkText = await cachedTranscripts(file, loaded.page)
    return {
      text: pageDigest(loaded.page, { file, location: locationOf(file), inkText })
    }
  }
}


/** Zeichen pro Seite bei read_pages — zusammen bleibt das unter dem Deckel je Werkzeugergebnis. */
const READ_PAGES_BUDGET = 7000
const READ_PAGES_MAX = 12

const readPages: Tool = {
  spec: {
    name: 'read_pages',
    description:
      'Liest mehrere Seiten in EINEM Aufruf als kompakte Textübersicht — für Zusammenfassungen ' +
      'ganzer Abschnitte, Vergleiche oder Lernzettel. Entweder `files` (Liste) oder `section` ' +
      '(alle Seiten eines Abschnitts, mit Unterabschnitten). Höchstens 12 Seiten; bei mehr ' +
      'in Runden lesen. Für die Details einer einzelnen Seite danach read_page.',
    parameters: {
      type: 'object',
      properties: {
        files: { type: 'array', items: { type: 'string' }, description: 'Pfade der Seiten.' },
        section: { type: 'string', description: 'Pfad eines Abschnitts.' },
        offset: { type: 'number', description: 'Bei section: ab der wievielten Seite (für weitere Runden).' }
      }
    }
  },
  describe: (args) => {
    const section = optStr(args, 'section')
    const n = Array.isArray(args.files) ? args.files.length : 0
    return section ? `liest den Abschnitt „${section.split('/').pop()}"` : `liest ${n} Seiten`
  },
  async run(args) {
    let files = Array.isArray(args.files)
      ? args.files.filter((f): f is string => typeof f === 'string').map((f) => (f.endsWith(PAGE_SUFFIX) ? f : `${f}${PAGE_SUFFIX}`))
      : []
    let total = files.length
    const offset = Math.max(0, Math.floor(optNum(args, 'offset') ?? 0))
    const section = optStr(args, 'section')
    if (!files.length && section) {
      const tree = await vault.readTree()
      const all = tree.notebooks.flatMap((nb) =>
        flattenSections(nb.sections)
          .filter(({ section: sec }) => sec.path === section || sec.path.startsWith(`${section}/`))
          .flatMap(({ section: sec }) => sec.pages.map((p) => p.file))
      )
      if (!all.length) throw new Error(`Im Abschnitt „${section}" gibt es keine Seiten (oder den Abschnitt nicht).`)
      total = all.length
      files = all.slice(offset, offset + READ_PAGES_MAX)
    }
    if (!files.length) throw new Error('Gib `files` oder `section` an.')
    const batch = files.slice(0, READ_PAGES_MAX)
    const per = Math.floor(READ_PAGES_BUDGET / batch.length)
    const parts = await Promise.all(
      batch.map(async (file) => {
        try {
          const loaded = await vault.readPage(file)
          const inkText = await cachedTranscripts(file, loaded.page)
          const digest = pageDigest(loaded.page, { file, location: locationOf(file), inkText })
          return digest.length > per ? `${digest.slice(0, per)}\n… (gekürzt — Details mit read_page)` : digest
        } catch (err) {
          return `${file}: nicht lesbar (${err instanceof Error ? err.message : String(err)})`
        }
      })
    )
    const shownTo = section ? offset + batch.length : batch.length
    const more = total > shownTo ? `\n\n(${total - shownTo} weitere Seiten — nächste Runde mit offset=${shownTo}.)` : ''
    return { text: parts.join('\n\n════════\n\n') + more }
  }
}

const readInk: Tool = {
  spec: {
    name: 'read_ink',
    description:
      'Liest handschriftliche Tintenblöcke einer Seite als Text. Blöcke, die noch nicht ' +
      'transkribiert sind, werden dabei einmalig durch das Vision-Modell geschickt und das ' +
      'Ergebnis gemerkt — ein zweiter Aufruf ist deshalb billig. Ohne `ids` werden alle Blöcke ' +
      'der Seite gelesen.',
    parameters: {
      type: 'object',
      properties: {
        file: { type: 'string', description: 'Pfad der Seite.' },
        ids: {
          type: 'array',
          items: { type: 'string' },
          description: 'Kürzel der gewünschten Blöcke, z. B. ["ink1","ink3"].'
        }
      },
      required: ['file']
    }
  },
  describe: (args) => `entziffert Handschrift in „${(optStr(args, 'file') ?? '').split('/').pop()}"`,
  async run(args, ctx) {
    const file = pageFile(args)
    const ids = Array.isArray(args.ids)
      ? args.ids.filter((v): v is string => typeof v === 'string')
      : undefined
    const loaded = await vault.readPage(file)
    if (!loaded.page.strokes.length) return { text: 'Auf dieser Seite steht keine Handschrift.' }

    const { transcripts, deferred } = await ensureTranscripts(file, loaded.page, ctx, ids)
    if (!transcripts.size && !deferred.length) {
      return { text: 'Keine passenden Tintenblöcke gefunden.' }
    }

    const lines = [...transcripts.values()].map((t) =>
      t.kind === 'drawing'
        ? `[${t.handle}] (Zeichnung) ${t.text}`
        : `[${t.handle}] ${t.text || '(nicht entzifferbar)'}`
    )
    if (deferred.length) {
      lines.push(
        `(Noch nicht gelesen: ${deferred.join(', ')} — ein weiterer read_ink-Aufruf holt sie nach.)`
      )
    }
    return { text: lines.join('\n\n') }
  }
}

const viewPage: Tool = {
  spec: {
    name: 'view_page',
    description:
      'Rendert eine Seite oder einen Ausschnitt als Bild und zeigt es dir. Nimm es, wenn es ' +
      'aufs Aussehen ankommt (Skizze, Diagramm, Formel, Anordnung) und immer dann, wenn der ' +
      'Inhalt in einem Bild oder auf einer PDF-Seite steckt — dann region auf dessen Kürzel ' +
      'setzen, also region="img1". Ein Ausschnitt ist schärfer und billiger als die ganze ' +
      'Seite. Reiner Text steht schon in read_page, Handschrift billiger in read_ink.',
    parameters: {
      type: 'object',
      properties: {
        file: { type: 'string', description: 'Pfad der Seite.' },
        region: {
          type: 'string',
          description:
            'Kürzel eines Elements oder Tintenblocks (z. B. "img1"), mehrere als Liste ' +
            '(["img1","img2"]) — dann kommen alle in einer Antwort zurück, höchstens vier. ' +
            'Auch möglich: vier Zahlen als "x0,y0,x1,y1" in Seitenkoordinaten. Ohne Angabe die ' +
            'ganze Seite.'
        }
      },
      required: ['file']
    }
  },
  describe: (args) => {
    const name = (optStr(args, 'file') ?? '').split('/').pop()
    const region = optStr(args, 'region')
    return region ? `sieht sich ${region} in „${name}" an` : `sieht sich „${name}" an`
  },
  async run(args, ctx) {
    const file = pageFile(args)
    const loaded = await vault.readPage(file)
    const wanted = regionHandles(args.region)

    // Mehrere Kürzel auf einmal: „fass die Seite zusammen" braucht bei vier eingefügten Bildern
    // sonst vier Runden durchs Modell, nur um viermal dasselbe zu tun.
    if (wanted.length) {
      const images: ChatImage[] = []
      const lines: string[] = []
      for (const handle of wanted.slice(0, MAX_VIEWS_PER_CALL)) {
        const direct = await directImage(file, loaded.page, handle).catch(() => null)
        if (direct) {
          images.push(direct)
          lines.push(`${handle}: Originaldatei`)
          continue
        }
        const box = resolveRegion(handle, loaded.page)
        const png = await ctx.invokeRenderer<string>('raster', { file, ...(box ? { region: box } : {}) })
        if (!png) throw new Error(`${handle} liess sich nicht rastern.`)
        images.push({ data: png, mime: 'image/png' })
        lines.push(`${handle}: gerendert`)
      }
      const rest = wanted.length - images.length
      return {
        text:
          `${images.length} Bild(er) aus „${loaded.page.title}" — ${lines.join(', ')}.` +
          (rest > 0 ? ` (${rest} weitere in einem zweiten Aufruf.)` : ''),
        images
      }
    }

    const region = resolveRegion(args.region, loaded.page)
    if (!region) {
      // Ganze Seite: eine lange Seite in Bändern, damit Schrift lesbar bleibt (statt eines auf
      // 1024 px gestauchten Bildes, auf dem Handschrift nur noch Krümel ist).
      const tiles = await ctx.invokeRenderer<{ region: number[]; png: string }[]>('rasterTiles', { file })
      if (tiles.length > 1) {
        return {
          text:
            `Die Seite „${loaded.page.title}" ist lang und kommt in ${tiles.length} Ausschnitten, von oben ` +
            `nach unten: ${tiles.map((t, i) => `${i + 1}: ${t.region.join(',')}`).join('; ')}. Für ` +
            'Feinheiten einen Ausschnitt mit region noch einmal einzeln ansehen.',
          images: tiles.map((t) => ({ data: t.png, mime: 'image/png' }))
        }
      }
    }
    const image = await ctx.invokeRenderer<string>('raster', {
      file,
      ...(region ? { region } : {})
    })
    if (!image) throw new Error('Die Seite liess sich nicht rastern.')

    return {
      text: `Bild von „${loaded.page.title}"${region ? ` (Ausschnitt ${region.join(',')})` : ''}.`,
      images: [{ data: image, mime: 'image/png' }]
    }
  }
}

/** Wie viele Bilder ein einzelner view_page-Aufruf höchstens zurückgibt. */
const MAX_VIEWS_PER_CALL = 4

/**
 * Die Kürzel aus `region` — eines oder mehrere. Ein Kasten „40,120,600,400" ist keines, und
 * eine Liste aus vier Zahlen auch nicht; die gehen weiter an resolveRegion().
 */
function regionHandles(raw: unknown): string[] {
  const isHandle = (v: unknown): v is string =>
    typeof v === 'string' && /^[a-z]+\d+$/i.test(v.trim())
  if (isHandle(raw)) return [raw.trim()]
  if (Array.isArray(raw) && raw.length && raw.every(isHandle)) return raw.map((v) => v.trim())
  return []
}

/**
 * „ink2" | „t1" | „40,120,600,400" | [40,120,600,400] → Kasten in Seitenkoordinaten.
 * Die Liste wird mit angenommen, weil Modelle die vier Zahlen gern als Array schicken, egal was
 * im Schema steht — daran soll der Aufruf nicht scheitern.
 */
function resolveRegion(
  raw: unknown,
  page: Parameters<typeof pageHandles>[0]
): [number, number, number, number] | null {
  if (raw == null) return null

  const numbers = Array.isArray(raw)
    ? raw.map(Number)
    : typeof raw === 'string'
      ? raw.split(/[,\s]+/).filter(Boolean).map(Number)
      : []
  if (numbers.length === 4 && numbers.every((n) => Number.isFinite(n))) {
    return [numbers[0], numbers[1], numbers[2], numbers[3]]
  }
  if (typeof raw !== 'string' || !raw.trim()) return null

  const handles = pageHandles(page)
  const ink = handles.ink.get(raw)
  if (ink) return ink.bbox

  const el = handles.elements.get(raw)
  if (el) {
    const size = elementBox(el)
    return [el.x, el.y, el.x + size.w, el.y + size.h]
  }
  throw new Error(`„${raw}" ist weder ein bekanntes Kürzel noch ein Kasten "x0,y0,x1,y1".`)
}

/**
 * Ein eingefügtes Bild direkt aus dem Vault, ohne den Umweg über das Rendern.
 *
 * Für ein Foto oder ein abfotografiertes Merkblatt ist das der bessere Weg: die Datei liegt
 * ohnehin da, sie geht in voller Schärfe ans Modell, und es spart den Roundtrip in den Renderer
 * samt Herunterskalieren der ganzen Seite. Nur wenn das Format unbekannt oder die Datei zu gross
 * ist, wird doch gerendert — dabei schrumpft sie auf eine vertretbare Kantenlänge.
 */
const DIRECT_MIME: Record<string, string> = {
  png: 'image/png',
  jpg: 'image/jpeg',
  jpeg: 'image/jpeg',
  gif: 'image/gif',
  webp: 'image/webp',
  bmp: 'image/bmp'
}

/** Darüber lieber rendern: ein 12-Megapixel-Foto würde sonst als Base64 durchs Kontextfenster. */
const MAX_DIRECT_BYTES = 2_500_000

async function directImage(file: string, page: Page, handle: string): Promise<ChatImage | null> {
  const el = pageHandles(page).elements.get(handle)
  if (el?.kind !== 'image') return null

  const mime = DIRECT_MIME[el.asset.split('.').pop()?.toLowerCase() ?? '']
  if (!mime) return null

  const bytes = await vault.readAsset(file.split('/').slice(0, -1).join('/'), el.asset)
  if (bytes.byteLength > MAX_DIRECT_BYTES) return null
  return { data: bytes.toString('base64'), mime }
}

/* ---------- Ändern ---------- */

/**
 * Wendet Ops auf eine Seite an: über den Store, wenn sie offen ist (Undo-Schritt, sofort
 * sichtbar), sonst direkt auf der Platte. Jede Änderung kommt ins Fahrtenbuch, damit sie sich im
 * Panel zurücknehmen lässt. Liefert, ob die Seite offen war.
 */
async function applyToPage(
  file: string,
  page: Page,
  mtimeMs: number,
  ops: Op[],
  ctx: ToolContext,
  label: string
): Promise<boolean> {
  // Was Vorhandenes überschreibt oder wegnimmt, sieht der Benutzer vorher (abschaltbar im Panel).
  // Reines Hinzufügen läuft ohne Rückfrage: das ist harmlos und mit einem Klick zurückgenommen.
  if (ops.some(isDestructive)) {
    const ok = await ctx.invokeRenderer<boolean>('confirmChanges', {
      file,
      title: page.title,
      items: describeOps(page, ops),
      ids: ops.flatMap((op) => (op.t === 'updEl' ? [op.id] : op.t === 'delEl' ? [op.el.id] : []))
    })
    if (ctx.signal.aborted) throw new Error('Abgebrochen.')
    if (!ok) {
      throw new Error(
        'Der Benutzer hat diese Änderung abgelehnt. Nicht noch einmal versuchen — frag nach, was er ' +
          'stattdessen möchte.'
      )
    }
  }
  const applied = await ctx.invokeRenderer<boolean>('editOpenPage', { file, ops })
  if (!applied) await vault.writePage(file, applyOps(page, ops), mtimeMs)
  record({ kind: 'ops', file, ops, label })
  return applied
}

function isDestructive(op: Op): boolean {
  return op.t === 'delEl' || op.t === 'delStroke' || op.t === 'updStroke' ||
    (op.t === 'updEl' && ('html' in op.after || 'rows' in op.after))
}

function short(text: string, max = 70): string {
  const t = text.replace(/\s+/g, ' ').trim()
  return t.length > max ? `${t.slice(0, max)}…` : t
}

function elText(el: Partial<PageElement>): string {
  if ('html' in el && typeof el.html === 'string') return stripHtml(el.html)
  if ('rows' in el && Array.isArray(el.rows)) return el.rows.flat().map((c) => stripHtml(String(c))).join(' · ')
  return ''
}

const KIND_NAME: Record<string, string> = {
  text: 'Textblock', table: 'Tabelle', shape: 'Form', image: 'Bild', pdf: 'PDF-Seite', file: 'Anlage', audio: 'Aufnahme'
}

/** Die Änderungen in Worten, für die Bestätigung im Panel. */
export function describeOps(page: Page, ops: Op[]): string[] {
  const { handleOf } = pageHandles(page)
  const byId = new Map(page.elements.map((el) => [el.id, el]))
  const out: string[] = []
  let strokesAdded = 0
  let strokesRemoved = 0
  let strokesMoved = 0
  for (const op of ops) {
    switch (op.t) {
      case 'addEl': {
        const text = elText(op.el)
        out.push(`+ neu: ${KIND_NAME[op.el.kind] ?? 'Element'}${text ? ` „${short(text)}"` : ''}`)
        break
      }
      case 'delEl': {
        const text = elText(op.el)
        out.push(`− löscht ${handleOf.get(op.el.id) ?? KIND_NAME[op.el.kind]}${text ? ` „${short(text)}"` : ''}`)
        break
      }
      case 'updEl': {
        const handle = handleOf.get(op.id) ?? op.id
        const before = byId.get(op.id)
        if ('html' in op.after || 'rows' in op.after) {
          out.push(`✎ ${handle}: „${short(elText(before ?? op.before), 50)}" → „${short(elText(op.after), 50)}"`)
        } else if ('x' in op.after || 'y' in op.after) {
          out.push(`↔ verschiebt ${handle}`)
        } else {
          out.push(`✎ ändert ${handle}`)
        }
        break
      }
      case 'addStroke':
        strokesAdded++
        break
      case 'delStroke':
        strokesRemoved++
        break
      case 'updStroke':
        strokesMoved++
        break
    }
  }
  if (strokesRemoved) out.push(`− löscht ${strokesRemoved} Striche Handschrift`)
  if (strokesMoved) out.push(`↔ verschiebt ${strokesMoved} Striche`)
  if (strokesAdded) out.push(`+ ${strokesAdded} Striche`)
  return out
}

const CLOSED_NOTE =
  '\n(Die Seite war nicht geöffnet und wurde direkt gespeichert; zurücknehmen lässt sich das über ' +
  '„Änderungen zurücknehmen" im Panel.)'

const editPage: Tool = {
  spec: {
    name: 'edit_page',
    description:
      'Ändert eine Seite. Alle Änderungen eines Aufrufs werden gemeinsam angewendet und lassen ' +
      'sich mit einem einzigen Strg+Z zurücknehmen — also lieber eine Liste schicken als mehrere ' +
      'Aufrufe. Elemente werden über ihre Kürzel aus read_page angesprochen. Vor dem Ändern ' +
      'immer erst read_page aufrufen, sonst stimmen die Kürzel nicht.\n' +
      'Mögliche Einträge in `ops`:\n' +
      '  {"op":"add_text","text":"..."}  — ohne x/y landet der Block unter dem bisherigen Inhalt.\n' +
      '        Mit "x","y" an eine feste Stelle, "w" setzt die Breite (Standard 380).\n' +
      '        Der Text darf #, ##, -, 1., **fett** und Aufgaben „[ ] …“ enthalten.\n' +
      '  {"op":"set_text","id":"t1","text":"..."}\n' +
      '  {"op":"move","id":"t1","x":100,"y":200}  — auch für Tintenblöcke (ink1 …)\n' +
      '  {"op":"delete","id":"t1"}  — geht auch für Handschrift: {"op":"delete","id":"ink1"}\n' +
      '  {"op":"add_table","rows":[["a","b"],["c","d"]]}  — erste Zeile ist die Kopfzeile\n' +
      '  {"op":"set_cell","id":"tb1","row":0,"col":1,"text":"..."}  — 0-basiert\n' +
      '  {"op":"add_shape","w":160,"h":100,"shape":"rect"}  — rect, rounded, ellipse, triangle,\n' +
      '        diamond, line, arrow',
    parameters: {
      type: 'object',
      properties: {
        file: { type: 'string', description: 'Pfad der Seite.' },
        ops: {
          type: 'array',
          items: { type: 'object' },
          description: 'Liste der Änderungen, siehe Beschreibung.'
        }
      },
      required: ['file', 'ops']
    }
  },
  describe: (args) => {
    const count = Array.isArray(args.ops) ? args.ops.length : 0
    return `ändert „${(optStr(args, 'file') ?? '').split('/').pop()}" (${count})`
  },
  async run(args, ctx) {
    const file = pageFile(args)
    const loaded = await vault.readPage(file)
    const { ops, notes } = buildOps(loaded.page, args.ops)

    // Ist die Seite gerade offen, muss die Änderung durch den Store des Renderers: nur dort
    // entsteht ein Undo-Schritt und nur dort sieht man sie sofort. Eine geschlossene Seite wird
    // direkt auf der Platte geändert — dasselbe Muster wie bei einer Tonaufnahme, die auf einer
    // inzwischen verlassenen Seite landet.
    const applied = await applyToPage(
      file,
      loaded.page,
      loaded.mtimeMs,
      ops,
      ctx,
      `${ops.length} Änderung(en) an ${file}`
    )
    return {
      text:
        `${ops.length} Änderung(en) angewendet:\n` +
        notes.map((n) => `- ${n}`).join('\n') +
        (applied ? '' : CLOSED_NOTE)
    }
  }
}


const convertInk: Tool = {
  spec: {
    name: 'convert_ink',
    description:
      'Wandelt Handschrift in getippten Text um: liest die Tintenblöcke (wie read_ink) und setzt ' +
      'den Text als Textblock auf die Seite. mode "beside" (Standard) stellt ihn rechts neben die ' +
      'Tinte, "below" darunter, "replace" ersetzt die Tinte durch den Text (die Striche werden ' +
      'gelöscht, Strg+Z holt sie zurück). Zeichnungen bleiben unangetastet. Ohne `ids` alle ' +
      'Blöcke der Seite — ist Handschrift ausgewählt, nimm deren Blöcke. `tidy`: true glättet den ' +
      'Text (Rechtschreibung, Satzzeichen, Aufzählungen) statt ihn wörtlich zu übernehmen; dann ' +
      'gibst du die geglätteten Texte selbst in `texts` mit (gleiche Reihenfolge wie ids).',
    parameters: {
      type: 'object',
      properties: {
        file: { type: 'string', description: 'Pfad der Seite.' },
        ids: { type: 'array', items: { type: 'string' }, description: 'Tintenblöcke, z. B. ["ink1","ink2"].' },
        mode: { type: 'string', enum: ['beside', 'below', 'replace'], description: 'Wohin der Text kommt.' },
        texts: {
          type: 'array',
          items: { type: 'string' },
          description: 'Optional: eigene (geglättete) Fassung je Block statt der wörtlichen Abschrift.'
        }
      },
      required: ['file']
    }
  },
  describe: (args) => `wandelt Handschrift in „${(optStr(args, 'file') ?? '').split('/').pop()}" in Text um`,
  async run(args, ctx) {
    const file = pageFile(args)
    const mode = optStr(args, 'mode') ?? 'beside'
    const ids = Array.isArray(args.ids) ? args.ids.filter((v): v is string => typeof v === 'string') : undefined
    const own = Array.isArray(args.texts) ? args.texts.filter((v): v is string => typeof v === 'string') : null
    const loaded = await vault.readPage(file)
    if (!loaded.page.strokes.length) return { text: 'Auf dieser Seite steht keine Handschrift.' }

    const handles = pageHandles(loaded.page)
    const wanted = ids ?? [...handles.ink.keys()]
    const { transcripts, deferred } = await ensureTranscripts(file, loaded.page, ctx, wanted)

    const raw: Record<string, unknown>[] = []
    const done: string[] = []
    const skipped: string[] = []
    wanted.forEach((handle, i) => {
      const block = handles.ink.get(handle)
      const t = transcripts.get(handle)
      if (!block || !t) return
      const text = own?.[i]?.trim() || t.text.trim()
      if (t.kind === 'drawing' || !text) {
        skipped.push(handle)
        return
      }
      const [x0, y0, x1, y1] = block.bbox
      const width = Math.max(220, Math.min(600, Math.round(x1 - x0)))
      const at =
        mode === 'replace'
          ? { x: Math.round(x0), y: Math.round(y0), w: width }
          : mode === 'below'
            ? { x: Math.round(x0), y: Math.round(y1 + 16), w: width }
            : { x: Math.round(x1 + 32), y: Math.round(y0), w: 380 }
      raw.push({ op: 'add_text', text, ...at })
      if (mode === 'replace') raw.push({ op: 'delete', id: handle })
      done.push(handle)
    })
    if (!raw.length) {
      return {
        text:
          'Nichts umgewandelt' +
          (skipped.length ? ` — ${skipped.join(', ')} sind Zeichnungen oder unleserlich.` : '.') +
          (deferred.length ? ` Noch nicht gelesen: ${deferred.join(', ')} (nochmal aufrufen).` : '')
      }
    }
    const { ops } = buildOps(loaded.page, raw)
    const applied = await applyToPage(file, loaded.page, loaded.mtimeMs, ops, ctx, `Handschrift → Text in ${file}`)
    return {
      text:
        `Umgewandelt: ${done.join(', ')}${mode === 'replace' ? ' (Tinte ersetzt)' : ''}.` +
        (skipped.length ? ` Ausgelassen (Zeichnung/unleserlich): ${skipped.join(', ')}.` : '') +
        (deferred.length ? ` Noch nicht gelesen: ${deferred.join(', ')} — nochmal aufrufen.` : '') +
        (applied ? '' : CLOSED_NOTE)
    }
  }
}

const createPage: Tool = {
  spec: {
    name: 'create_page',
    description:
      'Legt eine neue Seite in einem **Abschnitt** an — nicht in einem Notizbuch, dort wäre sie ' +
      'unsichtbar. Welche Abschnitte es gibt, sagt list_pages; fehlt der passende, erst ' +
      'create_section. Gib den Inhalt gleich als `text` mit, dann steht die Seite in einem Zug da.',
    parameters: {
      type: 'object',
      properties: {
        section: { type: 'string', description: 'Pfad des Abschnitts, z. B. "Mathe/Analysis".' },
        title: { type: 'string', description: 'Titel der Seite.' },
        text: {
          type: 'string',
          description:
            'Erster Textblock der Seite. Darf #, ##, -, 1. und **fett** enthalten. Weglassen ' +
            'für eine leere Seite.'
        }
      },
      required: ['section', 'title']
    }
  },
  describe: (args) => `legt „${optStr(args, 'title') ?? 'Seite'}" an`,
  async run(args) {
    // Gegen den Baum prüfen statt blind anlegen: eine Seite direkt in einem Notizbuch-Ordner
    // taucht im Fenster nie auf, weil dort nur Abschnitte nach Seiten durchsucht werden.
    const section = await requireSection(str(args, 'section'))
    const title = str(args, 'title')
    const text = optStr(args, 'text')
    const file = await vault.createPage(section, title)
    record({ kind: 'created', path: file, label: `Seite „${title}"` })
    if (!text) return { text: `Angelegt: ${file}\n(Noch leer — mit edit_page füllen.)` }

    // Den Inhalt gleich hinterher, über denselben Weg wie edit_page: eine frisch angelegte Seite
    // ist nie offen, also geht das direkt auf die Platte.
    const loaded = await vault.readPage(file)
    const { ops } = buildOps(loaded.page, [{ op: 'add_text', text }])
    await vault.writePage(file, applyOps(loaded.page, ops), loaded.mtimeMs)
    return { text: `Angelegt und gefüllt: ${file}` }
  }
}

const renamePage: Tool = {
  spec: {
    name: 'rename_page',
    description: 'Benennt eine Seite um. Der Dateipfad ändert sich dabei mit.',
    parameters: {
      type: 'object',
      properties: {
        file: { type: 'string', description: 'Pfad der Seite.' },
        title: { type: 'string', description: 'Neuer Titel.' }
      },
      required: ['file', 'title']
    }
  },
  describe: (args) => `benennt in „${optStr(args, 'title') ?? ''}" um`,
  async run(args, ctx) {
    const file = pageFile(args)
    // Eine offene Seite von aussen umzubenennen zöge dem Fenster den Dateipfad unter den Füssen
    // weg — der nächste Autosave schriebe ins Leere. Dann lieber nein sagen.
    const open = await ctx.invokeRenderer<string | null>('currentFile', {})
    if (open === file) {
      throw new Error(
        'Diese Seite ist gerade geöffnet; umbenennen geht nur über den Titel im Fenster.'
      )
    }
    const next = await vault.renameEntry(file, str(args, 'title'))
    record({ kind: 'renamed', from: file, to: next, label: `Umbenennung von ${file}` })
    return { text: `Heisst jetzt „${str(args, 'title')}": ${next}` }
  }
}


/* ---------- Anlagen ---------- */

const readPdf: Tool = {
  spec: {
    name: 'read_pdf',
    description:
      'Liest den Text einer eingefügten PDF-Seite — die Textebene des Dokuments, nicht ein Bild. ' +
      'Immer das hier vor view_page nehmen, wenn im Digest ein pdf-Element steht: es ist genauer ' +
      'und viel billiger. Nur wenn nichts zurückkommt, ist die PDF ein Scan und muss angesehen ' +
      'werden. Mit `pages` liest du zusätzliche Seiten des Dokuments.',
    parameters: {
      type: 'object',
      properties: {
        file: { type: 'string', description: 'Pfad der Notizseite.' },
        id: { type: 'string', description: 'Kürzel des PDF-Elements, z. B. "pdf1".' },
        pages: {
          type: 'string',
          description: 'Optionaler Bereich im Dokument, z. B. "7-9". Ohne Angabe die eingefügte Seite.'
        }
      },
      required: ['file', 'id']
    }
  },
  describe: (args) => `liest ${optStr(args, 'id') ?? 'die PDF'} als Text`,
  async run(args, ctx) {
    const file = pageFile(args)
    const loaded = await vault.readPage(file)
    const el = elementOf(loaded.page, str(args, 'id'))
    if (el.kind !== 'pdf') throw new Error(`„${args.id}" ist keine PDF-Seite.`)

    const range = /^(\d+)\s*[-–bis ]+\s*(\d+)$/.exec(optStr(args, 'pages') ?? '')
    const from = range ? Number(range[1]) : el.page
    const to = range ? Number(range[2]) : el.page

    const text = await ctx.invokeRenderer<string>('pdfText', {
      file,
      asset: el.asset,
      from,
      to: Math.min(to, from + 9)
    })
    if (!text.replace(/--- Seite[^\n]*\n/g, '').trim()) {
      return {
        text:
          `In ${args.id} steht keine Textebene — die PDF ist vermutlich ein Scan. ` +
          `Mit view_page und region="${args.id}" ansehen.`
      }
    }
    return { text }
  }
}

const readAttachment: Tool = {
  spec: {
    name: 'read_attachment',
    description:
      'Liest eine an die Seite angehängte Datei (Kürzel f1, f2 …) als Text: Textformate ' +
      '(.txt, .md, .csv, .json, Quelltext) und Office-Dateien — Word und .odt werden zu Absätzen, ' +
      'PowerPoint und .odp zu Folien samt Notizen, Excel und .ods zu Zeilen. Für PDF gibt es ' +
      'read_pdf, für Bilder view_page.',
    parameters: {
      type: 'object',
      properties: {
        file: { type: 'string', description: 'Pfad der Notizseite.' },
        id: { type: 'string', description: 'Kürzel der Anlage, z. B. "f1".' }
      },
      required: ['file', 'id']
    }
  },
  describe: (args) => `öffnet Anlage ${optStr(args, 'id') ?? ''}`,
  async run(args) {
    const file = pageFile(args)
    const loaded = await vault.readPage(file)
    const el = elementOf(loaded.page, str(args, 'id'))
    if (el.kind !== 'file') throw new Error(`„${args.id}" ist keine angehängte Datei.`)

    const ext = extOf(el.name)
    const office = officeKind(ext)
    const bytes = await vault.readAsset(sectionOf(file), el.asset)

    if (office) {
      return { text: `${el.name}:\n\n${officeText(office, readZip(bytes))}` }
    }
    if (!TEXT_EXT.includes(ext)) {
      throw new Error(
        `„${el.name}" ist kein lesbares Format (.${ext}). Lesbar sind Textdateien ` +
          `(${TEXT_EXT.join(', ')}), .docx, .pptx und .xlsx. Sonst hilft open_attachment.`
      )
    }
    return { text: `${el.name} (${bytes.byteLength} Bytes):\n\n${bytes.toString('utf8')}` }
  }
}

const editAttachment: Tool = {
  spec: {
    name: 'edit_attachment',
    description:
      'Schreibt eine angehängte Textdatei neu — der übergebene Text ersetzt ihren ganzen Inhalt. ' +
      'Vorher read_attachment, sonst überschreibst du, was du nicht kennst. Die alte Fassung ' +
      'bleibt als Datei im Vault liegen, weil Anlagen über ihren Inhalt benannt sind.',
    parameters: {
      type: 'object',
      properties: {
        file: { type: 'string', description: 'Pfad der Notizseite.' },
        id: { type: 'string', description: 'Kürzel der Anlage, z. B. "f1".' },
        text: { type: 'string', description: 'Der vollständige neue Inhalt.' }
      },
      required: ['file', 'id', 'text']
    }
  },
  describe: (args) => `schreibt Anlage ${optStr(args, 'id') ?? ''} neu`,
  async run(args, ctx) {
    const file = pageFile(args)
    const loaded = await vault.readPage(file)
    const el = elementOf(loaded.page, str(args, 'id'))
    if (el.kind !== 'file') throw new Error(`„${args.id}" ist keine angehängte Datei.`)
    const ext = extOf(el.name)
    if (officeKind(ext)) {
      throw new Error(
        `„${el.name}" ist eine Office-Datei — die schreibt man nicht als Ganzes neu. ` +
          'Dafür gibt es edit_office.'
      )
    }
    if (!TEXT_EXT.includes(ext)) throw new Error(`„${el.name}" ist kein Textformat (.${ext}).`)

    const bytes = Buffer.from(str(args, 'text'), 'utf8')
    const asset = await vault.importAsset(sectionOf(file), bytes, ext)
    // Anlagen sind inhaltsadressiert: neuer Inhalt = neue Datei. Die Seite muss also auf die
    // neue zeigen, und das geht über einen normalen Op — damit ist auch das ein Undo-Schritt.
    const ops: Op[] = [
      {
        t: 'updEl',
        id: el.id,
        before: { asset: el.asset, size: el.size },
        after: { asset, size: bytes.byteLength }
      }
    ]
    const applied = await ctx.invokeRenderer<boolean>('editOpenPage', { file, ops })
    if (!applied) await vault.writePage(file, applyOps(loaded.page, ops), loaded.mtimeMs)
    record({ kind: 'ops', file, ops, label: `${el.name} neu geschrieben` })
    return { text: `${el.name} neu geschrieben (${bytes.byteLength} Bytes).` }
  }
}

const openAttachment: Tool = {
  spec: {
    name: 'open_attachment',
    description:
      'Öffnet eine Anlage im Standardprogramm des Rechners — für alles, was sich hier nicht ' +
      'lesen lässt (Videos, Bildbearbeitung, alte .doc/.ppt). Das Programm läuft danach ' +
      'unabhängig weiter; du kannst es weder steuern noch wieder schliessen. Sag ihm das dazu, ' +
      'statt zu tun, als hättest du die Datei „geöffnet und bearbeitet".',
    parameters: {
      type: 'object',
      properties: {
        file: { type: 'string', description: 'Pfad der Notizseite.' },
        id: { type: 'string', description: 'Kürzel der Anlage.' }
      },
      required: ['file', 'id']
    }
  },
  describe: (args) => `öffnet ${optStr(args, 'id') ?? 'die Anlage'} im Standardprogramm`,
  async run(args) {
    const file = pageFile(args)
    const loaded = await vault.readPage(file)
    const el = elementOf(loaded.page, str(args, 'id'))
    if (!('asset' in el)) throw new Error(`„${args.id}" ist keine Datei.`)
    const problem = await shell.openPath(vault.assetFile(sectionOf(file), el.asset))
    if (problem) throw new Error(problem)
    return { text: 'Geöffnet.' }
  }
}


const editOffice: Tool = {
  spec: {
    name: 'edit_office',
    description:
      'Ändert eine angehängte Office-Datei (.docx, .pptx, .xlsx sowie .odt, .ods, .odp), ohne ' +
      'sie neu zu bauen: `replace` tauscht Textstellen aus, `append` hängt bei einem ' +
      'Textdokument Absätze und bei einer Tabelle eine Zeile ans Ende. ' +
      'Immer erst read_attachment — du musst den Wortlaut kennen, den du ersetzt, und er muss ' +
      'exakt stimmen. Formatierung, Bilder und Layout bleiben unberührt; die ersetzte Stelle ' +
      'übernimmt die Schrift der Stelle, an der sie beginnt.',
    parameters: {
      type: 'object',
      properties: {
        file: { type: 'string', description: 'Pfad der Notizseite.' },
        id: { type: 'string', description: 'Kürzel der Anlage, z. B. "f1".' },
        replace: {
          type: 'array',
          items: { type: 'object' },
          description: 'Liste von {"find":"alter Wortlaut","replace":"neuer Wortlaut"}.'
        },
        append: {
          type: 'string',
          description:
            'Bei .docx/.odt: Text, der als Absätze ans Ende kommt (je Zeile einer). Bei ' +
            '.xlsx/.ods: EINE neue Zeile ans Ende der Tabelle, Zellen mit | getrennt — genau so, ' +
            'wie read_attachment sie zeigt, z. B. "CLAUDE | 1 | Anmerkung".'
        }
      },
      required: ['file', 'id']
    }
  },
  describe: (args) => `ändert Office-Datei ${optStr(args, 'id') ?? ''}`,
  async run(args, ctx) {
    const file = pageFile(args)
    const loaded = await vault.readPage(file)
    const el = elementOf(loaded.page, str(args, 'id'))
    if (el.kind !== 'file') throw new Error(`„${args.id}" ist keine angehängte Datei.`)

    const ext = extOf(el.name)
    const kind = officeKind(ext)
    if (!kind) throw new Error(`„${el.name}" ist keine Office-Datei. Für Textdateien: edit_attachment.`)

    const pairs: Replacement[] = Array.isArray(args.replace)
      ? args.replace.flatMap((raw) => {
          const entry = raw as Record<string, unknown>
          const find = typeof entry?.find === 'string' ? entry.find : ''
          const replace = typeof entry?.replace === 'string' ? entry.replace : ''
          return find ? [{ find, replace }] : []
        })
      : []
    const append = optStr(args, 'append')
    if (!pairs.length && !append) throw new Error('Weder `replace` noch `append` angegeben.')

    let entries = readZip(await vault.readAsset(sectionOf(file), el.asset))
    const notes: string[] = []

    if (pairs.length) {
      const res = officeReplace(kind, entries, pairs)
      entries = res.entries
      pairs.forEach((pair, i) => {
        notes.push(
          res.counts[i]
            ? `„${pair.find}" ${res.counts[i]}× ersetzt`
            : `„${pair.find}" NICHT gefunden — Wortlaut prüfen`
        )
      })
      if (res.counts.every((n) => n === 0)) {
        // Mit Vorschlägen statt nur „nicht gefunden": sonst schickt das Modell denselben Aufruf
        // noch fünfmal. Häufigster Grund bei Tabellen: gesucht wurde eine ganze Zeile
        // („A | B | C"), in der Datei steht aber jede Zelle für sich.
        const near = officeSuggest(kind, entries, pairs[0].find)
        throw new Error(
          'Keine der gesuchten Stellen kommt vor; die Datei wurde nicht angefasst. ' +
            (kind === 'ods' || kind === 'xlsx'
              ? 'In einer Tabelle steht jede Zelle für sich — „A | B | C" aus read_attachment ist ' +
                'nur die Darstellung. Suche nach dem Inhalt EINER Zelle, oder hänge mit `append` ' +
                'eine ganze Zeile an. '
              : '') +
            (near.length ? `Tatsächlich vorhanden ist z. B.: ${near.map((t) => `„${t}"`).join(', ')}.` : '')
        )
      }
    }
    if (append) {
      if (kind === 'docx' || kind === 'odt') {
        entries = appendParagraphs(kind, entries, append)
        notes.push(`${append.split('\n').length} Absatz/Absätze angehängt`)
      } else if (kind === 'ods' || kind === 'xlsx') {
        // „Name | 1 | Anmerkung" ist genau die Schreibweise, in der read_attachment die Zeilen
        // zeigt — also darf sie auch so zurückkommen.
        const cells = append.split('|').map((cell) => cell.trim())
        entries = appendRow(kind, entries, cells)
        notes.push(`Zeile mit ${cells.length} Zelle(n) angehängt`)
      } else {
        throw new Error(
          '`append` geht bei Textdokumenten (.docx, .odt) und Tabellen (.xlsx, .ods), aber nicht ' +
            'bei Präsentationen — eine neue Folie legt man im Programm an.'
        )
      }
    }

    // Neue Datei, neuer Inhalts-Hash — die alte Fassung bleibt im Vault liegen und ist damit
    // die Sicherheitskopie, ohne dass wir eine anlegen müssten.
    const bytes = writeZip(entries)
    const asset = await vault.importAsset(sectionOf(file), bytes, ext)
    const ops: Op[] = [
      {
        t: 'updEl',
        id: el.id,
        before: { asset: el.asset, size: el.size },
        after: { asset, size: bytes.byteLength }
      }
    ]
    const applied = await ctx.invokeRenderer<boolean>('editOpenPage', { file, ops })
    if (!applied) await vault.writePage(file, applyOps(loaded.page, ops), loaded.mtimeMs)
    record({ kind: 'ops', file, ops, label: `${el.name} geändert` })

    return { text: `${el.name}: ${notes.join('; ')}.` }
  }
}

/* ---------- Ordnen ---------- */

/**
 * Der Speicherort für ein neues Notizbuch: der genannte, sonst der erste erreichbare. Ein Name
 * oder eine Kennung, die es nicht gibt, ist ein Fehler — lieber nachfragen als still woanders
 * anlegen.
 */
async function pickSpace(wanted: string | undefined): Promise<{ id: string; name: string }> {
  const spaces = (await vault.readTree()).spaces.filter((s) => s.available)
  if (!spaces.length) throw new Error('Kein Speicherort ist gerade erreichbar.')
  if (!wanted) return spaces[0]
  const match = spaces.find(
    (s) => s.id === wanted || s.name.toLowerCase() === wanted.toLowerCase()
  )
  if (!match) {
    throw new Error(
      `Speicherort „${wanted}" kenne ich nicht. Erreichbar sind: ${spaces.map((s) => s.name).join(', ')}.`
    )
  }
  return match
}

const createNotebook: Tool = {
  spec: {
    name: 'create_notebook',
    description:
      'Legt ein neues Notizbuch an. Seiten passen nicht direkt hinein — dafür braucht es darin ' +
      'mindestens einen Abschnitt (create_section). Ist mehr als ein Speicherort eingerichtet, ' +
      'den gewünschten mit `space` nennen.',
    parameters: {
      type: 'object',
      properties: {
        name: { type: 'string', description: 'Name des Notizbuchs.' },
        space: {
          type: 'string',
          description: 'Name des Speicherorts, z. B. „Nextcloud“. Ohne Angabe der erste erreichbare.'
        }
      },
      required: ['name']
    }
  },
  describe: (args) => `legt Notizbuch „${optStr(args, 'name') ?? ''}" an`,
  async run(args) {
    const space = await pickSpace(optStr(args, 'space'))
    const path = await vault.createNotebook(str(args, 'name'), space.id)
    record({ kind: 'created', path, label: `Notizbuch „${str(args, 'name')}"` })
    return { text: `Notizbuch angelegt: ${path} (Speicherort „${space.name}“)` }
  }
}

const createSection: Tool = {
  spec: {
    name: 'create_section',
    description:
      'Legt einen Abschnitt in einem Notizbuch an — oder einen Unterabschnitt, wenn `parent` ' +
      'ein Abschnitt ist. Erst darin können Seiten liegen.',
    parameters: {
      type: 'object',
      properties: {
        parent: { type: 'string', description: 'Pfad des Notizbuchs oder Abschnitts.' },
        name: { type: 'string', description: 'Name des Abschnitts.' }
      },
      required: ['parent', 'name']
    }
  },
  describe: (args) => `legt Abschnitt „${optStr(args, 'name') ?? ''}" an`,
  async run(args) {
    const path = await vault.createSection(str(args, 'parent'), str(args, 'name'))
    record({ kind: 'created', path, label: `Abschnitt „${str(args, 'name')}"` })
    return { text: `Abschnitt angelegt: ${path}` }
  }
}

const movePageTool: Tool = {
  spec: {
    name: 'move_page',
    description: 'Verschiebt eine Seite in einen anderen Abschnitt; ihre Anlagen ziehen mit um.',
    parameters: {
      type: 'object',
      properties: {
        file: { type: 'string', description: 'Pfad der Seite.' },
        section: { type: 'string', description: 'Zielabschnitt.' }
      },
      required: ['file', 'section']
    }
  },
  describe: (args) => `verschiebt nach „${optStr(args, 'section') ?? ''}"`,
  async run(args) {
    const file = pageFile(args)
    const section = await requireSection(str(args, 'section'))
    const next = await vault.movePage(file, section)
    record({ kind: 'moved', fromSection: sectionOf(file), to: next, label: `Verschieben von ${file}` })
    return { text: `Verschoben: ${next}` }
  }
}

const trashPage: Tool = {
  spec: {
    name: 'trash_page',
    description:
      'Verschiebt eine Seite in den Papierkorb des Vaults (.trash). Nur mit confirm=true, und ' +
      'nur, wenn der Benutzer genau diese Seite ausdrücklich weghaben will — nie „zum Aufräumen" ' +
      'von dir aus.',
    parameters: {
      type: 'object',
      properties: {
        file: { type: 'string', description: 'Pfad der Seite.' },
        confirm: { type: 'boolean', description: 'Muss true sein.' }
      },
      required: ['file', 'confirm']
    }
  },
  describe: (args) => `legt „${(optStr(args, 'file') ?? '').split('/').pop()}" in den Papierkorb`,
  async run(args) {
    if (args.confirm !== true) {
      throw new Error('Ohne confirm=true wird nichts gelöscht. Frag den Benutzer zuerst.')
    }
    const file = pageFile(args)
    const trashed = await vault.trashEntry(file)
    record({ kind: 'trashed', trashed, original: file, label: `Papierkorb: ${file}` })
    return { text: `In den Papierkorb verschoben: ${file} (liegt unter .trash und ist wiederherstellbar).` }
  }
}

const recentPages: Tool = {
  spec: {
    name: 'recent_pages',
    description:
      'Die zuletzt geänderten Seiten, neueste zuerst. Für Fragen wie „woran habe ich diese Woche ' +
      'gearbeitet" oder um ohne Suchbegriff einen Einstieg zu finden.',
    parameters: {
      type: 'object',
      properties: { limit: { type: 'number', description: 'Höchstzahl, Standard 10.' } }
    }
  },
  describe: () => 'sieht nach, was zuletzt geändert wurde',
  async run(args) {
    const limit = Math.min(optNum(args, 'limit') ?? 10, 30)
    const tree = await vault.readTree()
    const pages = tree.notebooks.flatMap((nb) =>
      flattenSections(nb.sections).flatMap(({ section, trail }) =>
        section.pages.map((page) => ({ ...page, where: `${nb.name} / ${trail}` }))
      )
    )
    pages.sort((a, b) => b.modified - a.modified)
    if (!pages.length) return { text: 'Der Vault ist leer.' }
    return {
      text: pages
        .slice(0, limit)
        .map(
          (p) =>
            `- ${new Date(p.modified).toISOString().slice(0, 16).replace('T', ' ')}  ${p.file}` +
            `\n  „${p.title}" — ${p.where}`
        )
        .join('\n')
    }
  }
}


/* ---------- Aufgaben und Tags ---------- */

/** Kennung einer getaggten Zeile für das Modell: Seite, Textblock und Position darin. */
function taskRef(t: TagEntry): string {
  return `${t.file}#${t.elId}:${t.index}`
}

function parseTaskRef(raw: string): { file: string; elId: string; index: number } {
  const m = /^(.+)#([^#:]+):(\d+)$/.exec(raw.trim())
  if (!m) throw new Error(`„${raw}" ist keine gültige Aufgaben-Kennung — list_tasks zeigt sie (ref: …).`)
  return { file: m[1], elId: m[2], index: Number(m[3]) }
}

const listTasks: Tool = {
  spec: {
    name: 'list_tasks',
    description:
      'Listet Aufgaben (Kästchen) und andere markierte Zeilen (Wichtig, Frage, Idee, Definition) ' +
      'aus allen Notizen. Für „was steht noch an?", „welche offenen Fragen habe ich?" und vor ' +
      'set_task. Jede Zeile trägt eine ref, mit der set_task sie abhakt.',
    parameters: {
      type: 'object',
      properties: {
        status: {
          type: 'string',
          enum: ['open', 'done', 'all'],
          description: 'Nur für Aufgaben: offene (Standard), erledigte oder alle.'
        },
        tag: {
          type: 'string',
          enum: ['todo', 'important', 'question', 'idea', 'definition', 'any'],
          description: 'Welche Markierung. Standard: todo (Aufgaben).'
        },
        scope: {
          type: 'string',
          description: 'Optional: nur in diesem Notizbuch/Abschnitt (Pfad-Anfang) oder auf dieser Seite.'
        }
      }
    }
  },
  describe: (args) => (optStr(args, 'tag') && optStr(args, 'tag') !== 'todo' ? 'sieht markierte Zeilen durch' : 'sieht die Aufgaben durch'),
  async run(args) {
    const status = optStr(args, 'status') ?? 'open'
    const tag = optStr(args, 'tag') ?? 'todo'
    const scope = optStr(args, 'scope')
    const all = await listTags()
    const picked = all.filter((t) => {
      if (scope && !t.file.startsWith(scope)) return false
      if (tag === 'any') return true
      if (tag === 'todo') {
        if (status === 'open') return t.tag === 'todo'
        if (status === 'done') return t.tag === 'done'
        return t.tag === 'todo' || t.tag === 'done'
      }
      return t.tag === tag
    })
    if (!picked.length) return { text: 'Keine passenden Einträge gefunden.' }
    const lines = picked.slice(0, 150).map(
      (t) => `${tagPrefix(t.tag) || '- '}${t.text}\n   ${t.notebook} / ${t.section} / ${t.title}  (ref: ${taskRef(t)})`
    )
    if (picked.length > 150) lines.push(`… und ${picked.length - 150} weitere (mit scope eingrenzen).`)
    return { text: lines.join('\n') }
  }
}

const setTask: Tool = {
  spec: {
    name: 'set_task',
    description:
      'Hakt Aufgaben ab oder öffnet sie wieder. `refs` kommen aus list_tasks. Mehrere auf einmal ' +
      'sind ein einziger Aufruf.',
    parameters: {
      type: 'object',
      properties: {
        refs: { type: 'array', items: { type: 'string' }, description: 'Kennungen aus list_tasks.' },
        done: { type: 'boolean', description: 'true = erledigt (Standard), false = wieder offen.' }
      },
      required: ['refs']
    }
  },
  describe: (args) => {
    const n = Array.isArray(args.refs) ? args.refs.length : 0
    return args.done === false ? `öffnet ${n} Aufgabe(n) wieder` : `hakt ${n} Aufgabe(n) ab`
  },
  async run(args, ctx) {
    const refs = Array.isArray(args.refs) ? args.refs.filter((r): r is string => typeof r === 'string') : []
    if (!refs.length) throw new Error('Argument „refs" fehlt.')
    const tag = args.done === false ? 'todo' : 'done'
    const byFile = new Map<string, { elId: string; index: number }[]>()
    for (const raw of refs) {
      const r = parseTaskRef(raw)
      byFile.set(r.file, [...(byFile.get(r.file) ?? []), r])
    }
    const done: string[] = []
    const missing: string[] = []
    for (const [file, items] of byFile) {
      const loaded = await vault.readPage(file)
      let page = loaded.page
      const ops: Op[] = []
      for (const it of items) {
        const step = retagOps(page, it.elId, it.index, tag)
        if (!step) {
          missing.push(`${file}#${it.elId}:${it.index}`)
          continue
        }
        page = applyOps(page, step)
        ops.push(...step)
      }
      if (!ops.length) continue
      await applyToPage(file, loaded.page, loaded.mtimeMs, ops, ctx, `${ops.length} Aufgabe(n) in ${file}`)
      done.push(`${ops.length} in ${file.split('/').pop()}`)
    }
    return {
      text:
        (done.length ? `Erledigt: ${done.join(', ')}.` : 'Nichts geändert.') +
        (missing.length ? ` Nicht gefunden (Seite inzwischen geändert? list_tasks neu aufrufen): ${missing.join(', ')}` : '')
    }
  }
}

const openPageTool: Tool = {
  spec: {
    name: 'open_page',
    description:
      'Öffnet eine Seite im Fenster, sodass der Benutzer sie vor sich hat. Nimm es, wenn er ' +
      'sagt „zeig mir …" oder wenn du gerade etwas auf einer anderen Seite angelegt hast.',
    parameters: {
      type: 'object',
      properties: { file: { type: 'string', description: 'Pfad der Seite.' } },
      required: ['file']
    }
  },
  describe: (args) => `öffnet „${(optStr(args, 'file') ?? '').split('/').pop()}"`,
  async run(args, ctx) {
    const file = pageFile(args)
    await vault.readPage(file)
    const ok = await ctx.invokeRenderer<boolean>('openPage', { file })
    return { text: ok ? `Geöffnet: ${file}` : 'Die Seite liess sich nicht öffnen.' }
  }
}

export const TOOLS: Tool[] = [
  readContext,
  searchNotes,
  recentPages,
  listPages,
  readPage,
  readPages,
  readInk,
  viewPage,
  readPdf,
  readAttachment,
  listTasks,
  editPage,
  setTask,
  convertInk,
  editAttachment,
  editOffice,
  createPage,
  createSection,
  createNotebook,
  renamePage,
  movePageTool,
  trashPage,
  openPageTool,
  openAttachment
]

export function toolByName(name: string): Tool | undefined {
  return TOOLS.find((t) => t.spec.name === name)
}

export function toolSpecs(): ToolSpec[] {
  return TOOLS.map((t) => t.spec)
}
