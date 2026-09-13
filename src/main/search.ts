import { readPage, readTree } from './vault.js'
import { flattenSections } from '../shared/tree.js'

export interface SearchHit {
  file: string
  title: string
  notebook: string
  section: string
  /** Leer, wenn nur der Titel getroffen hat. */
  snippet: string
}

const MAX_HITS = 40

/** Kein DOM im Main-Prozess verfügbar — reicht für unsere kleine erlaubte Tag-Menge. */
function stripHtml(html: string): string {
  return html
    .replace(/<(script|style)[^>]*>[\s\S]*?<\/\1>/gi, ' ')
    .replace(/<[^>]+>/g, ' ')
    .replace(/&nbsp;/gi, ' ')
    .replace(/&amp;/gi, '&')
    .replace(/&lt;/gi, '<')
    .replace(/&gt;/gi, '>')
    .replace(/&quot;/gi, '"')
    .replace(/&#39;/gi, "'")
    .replace(/\s+/g, ' ')
    .trim()
}

function snippetAround(text: string, q: string): string {
  const idx = text.toLowerCase().indexOf(q)
  if (idx < 0) return text.slice(0, 90)
  const start = Math.max(0, idx - 30)
  const end = Math.min(text.length, idx + q.length + 60)
  return (start > 0 ? '…' : '') + text.slice(start, end) + (end < text.length ? '…' : '')
}

/**
 * MVP-Volltextsuche: läuft über jede Seite im Vault und vergleicht Titel + Textinhalt. Für ein
 * paar tausend Seiten schnell genug (siehe Plan) — SQLite-FTS5 ist für später vorgesehen, falls
 * der Vault deutlich größer wird.
 */
export async function searchVault(query: string): Promise<SearchHit[]> {
  const q = query.trim().toLowerCase()
  if (!q) return []

  const tree = await readTree()
  const hits: SearchHit[] = []

  outer: for (const nb of tree.notebooks) {
    // Flach durch alle Ebenen: ein Treffer in einer Untergruppe darf nicht unsichtbar bleiben.
    for (const { section: sec, trail } of flattenSections(nb.sections)) {
      for (const ref of sec.pages) {
        const titleMatch = ref.title.toLowerCase().includes(q)
        let bodyText = ''
        let bodyMatch = false
        try {
          const loaded = await readPage(ref.file)
          bodyText = loaded.page.elements
            .map((e) =>
              e.kind === 'text'
                ? stripHtml(e.html)
                : e.kind === 'table'
                  ? e.rows.flat().map(stripHtml).join(' ')
                  : ''
            )
            .join(' ')
          bodyMatch = bodyText.toLowerCase().includes(q)
        } catch {
          // Seite kaputt/unlesbar — einfach überspringen statt die ganze Suche abzubrechen.
        }
        if (!titleMatch && !bodyMatch) continue
        hits.push({
          file: ref.file,
          title: ref.title,
          notebook: nb.name,
          section: trail,
          snippet: bodyMatch ? snippetAround(bodyText, q) : ''
        })
        if (hits.length >= MAX_HITS * 2) break outer
      }
    }
  }

  hits.sort((a, b) => Number(b.title.toLowerCase().includes(q)) - Number(a.title.toLowerCase().includes(q)))
  return hits.slice(0, MAX_HITS)
}
