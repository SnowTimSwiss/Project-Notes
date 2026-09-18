import { ulid } from 'ulid'
import type {
  Page,
  PageElement,
  ShapeElement,
  ShapeKind,
  Stroke,
  TableElement,
  TextElement
} from '../../shared/types.js'
import type { Op } from '../../shared/ops.js'
import { pageHandles, stripHtml } from '../../shared/digest.js'
import { elementBox } from '../../shared/elements.js'
import { textToHtml } from '../../shared/markup.js'

/**
 * Übersetzt die Änderungswünsche des Modells in Seiten-Ops.
 *
 * Das Modell spricht absichtlich eine kleinere, bequemere Sprache als das Datenmodell: es nennt
 * Kürzel statt ULIDs, schreibt Text statt HTML und kennt kein z. Hier wird daraus das, was
 * applyOps() erwartet — und alles, was sich nicht auflösen lässt, fliegt mit einer Meldung raus,
 * die zurück ans Modell geht, statt still danebenzugreifen.
 */

export interface EditResult {
  ops: Op[]
  /** Menschenlesbare Zeile je Änderung, fürs Panel und als Antwort ans Modell. */
  notes: string[]
}

const SHAPES: ShapeKind[] = ['rect', 'rounded', 'ellipse', 'triangle', 'diamond', 'line', 'arrow']

function num(raw: unknown, fallback: number): number {
  if (typeof raw === 'number' && Number.isFinite(raw)) return raw
  if (typeof raw === 'string' && raw.trim() && Number.isFinite(Number(raw))) return Number(raw)
  return fallback
}

function requireStr(raw: unknown, what: string): string {
  if (typeof raw !== 'string' || !raw.trim()) throw new Error(`„${what}" fehlt.`)
  return raw.trim()
}

function topZ(page: Page): number {
  return page.elements.reduce((max, el) => Math.max(max, el.z), 0) + 1
}

/** Linker Rand und Abstand, wenn das Modell keine Koordinaten nennt. */
const MARGIN = 40
const GAP = 24

/**
 * Höhe eines Elements — wie elementBox(), aber für Textblöcke geschätzt statt pauschal 60.
 * Die echte Höhe kennt nur das DOM; hier geht es nur darum, dass ein angehängter Block nicht
 * im vorigen landet, und dafür ist Zeilenumbruch auf ~8 Punkt pro Zeichen genau genug.
 */
function heightOf(el: PageElement): number {
  if (el.kind !== 'text') return elementBox(el).h
  const text = stripHtml(el.html)
  const perLine = Math.max(1, Math.floor(el.w / 8))
  const lines = text.split('\n').reduce((sum, line) => sum + Math.max(1, Math.ceil(line.length / perLine)), 0)
  return Math.max(60, lines * 28 + 16)
}

/**
 * Wohin ein neues Element kommt, wenn das Modell x/y weglässt: links bündig mit dem, was schon
 * da ist, und unter allem. Das trifft fast immer das, was gemeint war („schreib das dazu"), und
 * verhindert den häufigsten Fehler — alles bei 40,40 übereinanderzustapeln.
 */
function placement(args: Record<string, unknown>, laid: PageElement[]): { x: number; y: number } {
  const hasX = args.x != null && args.x !== ''
  const hasY = args.y != null && args.y !== ''
  if (hasX && hasY) return { x: num(args.x, MARGIN), y: num(args.y, MARGIN) }
  if (!laid.length) return { x: num(args.x, MARGIN), y: num(args.y, MARGIN) }

  const left = Math.min(...laid.map((el) => el.x))
  const bottom = Math.max(...laid.map((el) => el.y + heightOf(el)))
  return { x: hasX ? num(args.x, left) : left, y: hasY ? num(args.y, bottom + GAP) : bottom + GAP }
}

export function buildOps(page: Page, rawOps: unknown): EditResult {
  if (!Array.isArray(rawOps) || !rawOps.length) {
    throw new Error('`ops` muss eine nichtleere Liste von Änderungen sein.')
  }

  const handles = pageHandles(page)
  const ops: Op[] = []
  const notes: string[] = []
  // Mitzählen, damit mehrere add_* in einem Aufruf nicht alle dasselbe z bekommen.
  let z = topZ(page)
  // Was schon auf der Seite liegt, plus das in diesem Aufruf Hinzugefügte: sonst setzt die
  // zweite automatisch platzierte Einfügung auf derselben Höhe wie die erste an.
  const laid: PageElement[] = [...page.elements]

  /** Kürzel → Element. Fehlt es, bekommt das Modell einen brauchbaren Hinweis. */
  const resolve = (raw: unknown): PageElement => {
    const handle = requireStr(raw, 'id')
    const el = handles.elements.get(handle)
    if (el) return el
    if (handles.ink.has(handle)) {
      throw new Error(
        `„${handle}" ist Handschrift. Löschen und Verschieben gehen, Text ändern nicht — ` +
          'Striche haben keinen Text, den man setzen könnte.'
      )
    }
    throw new Error(
      `Kein Element „${handle}" auf dieser Seite. Bekannt sind: ${[...handles.elements.keys()].join(', ') || '(keine)'}.`
    )
  }

  /** Die Striche eines Tintenblocks — oder null, wenn das Kürzel gar keiner ist. */
  const inkStrokes = (raw: unknown): Stroke[] | null => {
    const handle = typeof raw === 'string' ? raw.trim() : ''
    const block = handles.ink.get(handle)
    if (!block) return null
    const wanted = new Set(block.strokeIds)
    return page.strokes.filter((stroke) => wanted.has(stroke.id))
  }

  for (const [i, entry] of rawOps.entries()) {
    if (!entry || typeof entry !== 'object') throw new Error(`Änderung ${i + 1} ist kein Objekt.`)
    const args = entry as Record<string, unknown>
    const kind = requireStr(args.op, 'op')

    switch (kind) {
      case 'add_text': {
        const at = placement(args, laid)
        const el: TextElement = {
          kind: 'text',
          id: ulid(),
          x: at.x,
          y: at.y,
          w: num(args.w, 380),
          z: z++,
          html: textToHtml(requireStr(args.text, 'text'))
        }
        ops.push({ t: 'addEl', el })
        laid.push(el)
        notes.push(`Textblock bei ${el.x},${el.y} eingefügt`)
        break
      }

      case 'set_text': {
        const el = resolve(args.id)
        if (el.kind !== 'text') throw new Error(`„${args.id}" ist kein Textblock.`)
        ops.push({
          t: 'updEl',
          id: el.id,
          before: { html: el.html },
          after: { html: textToHtml(requireStr(args.text, 'text')) }
        })
        notes.push(`Text in ${args.id} ersetzt`)
        break
      }

      case 'move': {
        // Handschrift hat keine x/y, sondern Punkte — verschieben heisst hier: alle Striche des
        // Blocks neu setzen. Weg und Rückweg bleiben dabei je ein Op-Paar, also undo-fähig.
        const strokes = inkStrokes(args.id)
        if (strokes) {
          if (!strokes.length) throw new Error(`Zu „${args.id}" gibt es keine Striche mehr.`)
          const box = handles.ink.get(String(args.id))!.bbox
          const dx = num(args.x, box[0]) - box[0]
          const dy = num(args.y, box[1]) - box[1]
          for (const stroke of strokes) {
            const points = stroke.points.map((value, i) =>
              i % 3 === 0 ? value + dx : i % 3 === 1 ? value + dy : value
            )
            const moved: Stroke = {
              ...stroke,
              points,
              bbox: [
                stroke.bbox[0] + dx,
                stroke.bbox[1] + dy,
                stroke.bbox[2] + dx,
                stroke.bbox[3] + dy
              ]
            }
            ops.push({ t: 'delStroke', stroke }, { t: 'addStroke', stroke: moved })
          }
          notes.push(`${args.id} um ${Math.round(dx)},${Math.round(dy)} verschoben`)
          break
        }
        const el = resolve(args.id)
        const x = num(args.x, el.x)
        const y = num(args.y, el.y)
        ops.push({ t: 'updEl', id: el.id, before: { x: el.x, y: el.y }, after: { x, y } })
        notes.push(`${args.id} nach ${x},${y} verschoben`)
        break
      }

      case 'delete': {
        const strokes = inkStrokes(args.id)
        if (strokes) {
          if (!strokes.length) throw new Error(`Zu „${args.id}" gibt es keine Striche mehr.`)
          for (const stroke of strokes) ops.push({ t: 'delStroke', stroke })
          notes.push(`${args.id} gelöscht (${strokes.length} Striche)`)
          break
        }
        const el = resolve(args.id)
        ops.push({ t: 'delEl', el })
        notes.push(`${args.id} gelöscht`)
        break
      }

      case 'add_table': {
        const rows = args.rows
        if (!Array.isArray(rows) || !rows.length) throw new Error('`rows` fehlt oder ist leer.')
        const cells = rows.map((row) =>
          Array.isArray(row) ? row.map((cell) => textToHtml(String(cell ?? ''))) : [textToHtml(String(row ?? ''))]
        )
        const columns = Math.max(...cells.map((r) => r.length))
        // Alle Zeilen auf dieselbe Spaltenzahl bringen — TableBlock rechnet fest damit.
        const normalized = cells.map((row) => [...row, ...Array(columns - row.length).fill('')])
        const at = placement(args, laid)
        const el: TableElement = {
          kind: 'table',
          id: ulid(),
          x: at.x,
          y: at.y,
          z: z++,
          colWidths: Array(columns).fill(160),
          rows: normalized
        }
        ops.push({ t: 'addEl', el })
        laid.push(el)
        notes.push(`Tabelle ${normalized.length}×${columns} eingefügt`)
        break
      }

      case 'set_cell': {
        const el = resolve(args.id)
        if (el.kind !== 'table') throw new Error(`„${args.id}" ist keine Tabelle.`)
        const row = num(args.row, -1)
        const col = num(args.col, -1)
        if (!el.rows[row] || el.rows[row][col] === undefined) {
          throw new Error(
            `Zelle ${row},${col} gibt es nicht — die Tabelle ist ${el.rows.length}×${el.colWidths.length} (0-basiert).`
          )
        }
        const next = el.rows.map((r) => [...r])
        next[row][col] = textToHtml(String(args.text ?? ''))
        ops.push({ t: 'updEl', id: el.id, before: { rows: el.rows }, after: { rows: next } })
        notes.push(`Zelle ${row},${col} in ${args.id} gesetzt`)
        break
      }

      case 'add_shape': {
        const shape = requireStr(args.shape, 'shape') as ShapeKind
        if (!SHAPES.includes(shape)) {
          throw new Error(`„${shape}" ist keine Form. Möglich: ${SHAPES.join(', ')}.`)
        }
        const at = placement(args, laid)
        const el: ShapeElement = {
          kind: 'shape',
          id: ulid(),
          x: at.x,
          y: at.y,
          w: Math.max(12, num(args.w, 160)),
          h: Math.max(12, num(args.h, 100)),
          z: z++,
          shape,
          stroke: typeof args.stroke === 'string' ? args.stroke : '#201e1d',
          fill: typeof args.fill === 'string' ? args.fill : null,
          strokeWidth: Math.max(1, num(args.strokeWidth, 2))
        }
        ops.push({ t: 'addEl', el })
        laid.push(el)
        notes.push(`Form ${shape} eingefügt`)
        break
      }

      default:
        throw new Error(
          `Unbekannte Änderung „${kind}". Möglich: add_text, set_text, move, delete, ` +
            `add_table, set_cell, add_shape.`
        )
    }
  }

  return { ops, notes }
}
