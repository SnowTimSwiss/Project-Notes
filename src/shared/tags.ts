/**
 * Tags wie in OneNote: eine Zeile (Absatz, Listenpunkt, Überschrift) trägt `data-tag="…"`.
 * Das Symbol zeichnet das Stylesheet davor — im HTML steht nur der Name, damit die Seitendatei
 * lesbar bleibt und der Hauptprozess (ohne DOM) Tags per Regex finden kann.
 */

export type TagId = 'todo' | 'done' | 'important' | 'question' | 'idea' | 'definition'

export interface TagDef {
  id: TagId
  label: string
  /** Zeichen im Symbol; die Aufgabe hat ein Kästchen und kommt ohne aus. */
  glyph: string
  color: string
}

export const TAGS: TagDef[] = [
  { id: 'todo', label: 'Aufgabe', glyph: '', color: '#2563eb' },
  { id: 'done', label: 'Erledigt', glyph: '✓', color: '#16a34a' },
  { id: 'important', label: 'Wichtig', glyph: '★', color: '#d97706' },
  { id: 'question', label: 'Frage', glyph: '?', color: '#0891b2' },
  { id: 'idea', label: 'Idee', glyph: '✦', color: '#7c3aed' },
  { id: 'definition', label: 'Definition', glyph: '=', color: '#db2777' }
]

/** Strg+Ziffer — wie bei OneNote. Erledigt hat keins: es entsteht durch Abhaken. */
export const TAG_SHORTCUTS: Partial<Record<TagId, string>> = {
  todo: '1',
  important: '2',
  question: '3',
  idea: '4',
  definition: '5'
}

export const TAG_IDS: ReadonlySet<string> = new Set(TAGS.map((t) => t.id))

export function tagDef(id: string): TagDef | undefined {
  return TAGS.find((t) => t.id === id)
}

/** Kurze Textmarke für das, was ein Sprachmodell oder die Suche liest. */
export function tagPrefix(id: string): string {
  switch (id) {
    case 'todo':
      return '[ ] '
    case 'done':
      return '[x] '
    case 'important':
      return '(Wichtig) '
    case 'question':
      return '(Frage) '
    case 'idea':
      return '(Idee) '
    case 'definition':
      return '(Definition) '
    default:
      return ''
  }
}

export interface FoundTag {
  tag: TagId
  text: string
}

function plain(html: string): string {
  return html
    .replace(/<br\s*\/?>/gi, ' ')
    .replace(/<[^>]+>/g, '')
    .replace(/&nbsp;/gi, ' ')
    .replace(/&lt;/gi, '<')
    .replace(/&gt;/gi, '>')
    .replace(/&quot;/gi, '"')
    .replace(/&#39;/gi, "'")
    .replace(/&amp;/gi, '&')
    .replace(/\s+/g, ' ')
    .trim()
}

/** Alle getaggten Zeilen eines Textblocks, in Lesereihenfolge. Läuft ohne DOM. */
export function extractTags(html: string): FoundTag[] {
  const out: FoundTag[] = []
  const re = /<(div|p|li|h[1-3])\b[^>]*\sdata-tag="(\w+)"[^>]*>([\s\S]*?)<\/\1>/gi
  for (const m of html.matchAll(re)) {
    if (!TAG_IDS.has(m[2])) continue
    out.push({ tag: m[2] as TagId, text: plain(m[3]) })
  }
  return out
}

export interface TagEntry extends FoundTag {
  file: string
  title: string
  space: string
  notebook: string
  /** Vault-Pfad des Notizbuchs — zum Eingrenzen auf das aktive Notizbuch. */
  notebookPath: string
  section: string
}
