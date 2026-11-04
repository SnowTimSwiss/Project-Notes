import { readPage, readTree } from './vault.js'
import { flattenSections } from '../shared/tree.js'
import { stripHtml } from '../shared/digest.js'
import { cachedTranscripts } from './ai/ink.js'

export interface SearchHit {
  file: string
  title: string
  /** Speicherort, zu dem das Notizbuch gehört — Notizbücher dürfen in mehreren Orten gleich heissen. */
  space: string
  notebook: string
  section: string
  /** Leer, wenn nur der Titel getroffen hat. */
  snippet: string
}

const MAX_HITS = 40

function snippetAround(text: string, q: string): string {
  text = text.replace(/\s+/g, ' ')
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
 *
 * Alle Seiten parallel statt nacheinander lesen — sonst wird aus einem Netzwerk-Mount
 * (Nextcloud/WebDAV via gvfs) eine Suche, die pro Seite einen eigenen Roundtrip wartet und bei
 * ein paar hundert Seiten mehrere zehn Sekunden dauert.
 */
export async function searchVault(query: string): Promise<SearchHit[]> {
  const q = query.trim().toLowerCase()
  if (!q) return []

  const tree = await readTree()

  const refs = tree.notebooks.flatMap((nb) =>
    // Flach durch alle Ebenen: ein Treffer in einer Untergruppe darf nicht unsichtbar bleiben.
    flattenSections(nb.sections).flatMap(({ section: sec, trail }) =>
      sec.pages.map((ref) => ({ ref, space: nb.spaceName, notebook: nb.name, trail }))
    )
  )

  const hits = (
    await Promise.all(
      refs.map(async ({ ref, space, notebook, trail }): Promise<SearchHit | null> => {
        const titleMatch = ref.title.toLowerCase().includes(q)
        let bodyText = ''
        let bodyMatch = false
        try {
          const loaded = await readPage(ref.file)
          const elementText = loaded.page.elements
            .map((e) =>
              e.kind === 'text'
                ? stripHtml(e.html)
                : e.kind === 'table'
                  ? e.rows.flat().map(stripHtml).join(' ')
                  : ''
            )
            .join(' ')
          // Handschrift zählt mit, soweit sie schon transkribiert ist — dieselbe Sidecar-Datei,
          // die auch der Assistent füllt. Ohne Modellaufruf: die Suche soll schnell bleiben.
          const inkText = [...(await cachedTranscripts(ref.file, loaded.page)).values()].join(' ')
          bodyText = inkText ? `${elementText} ${inkText}` : elementText
          bodyMatch = bodyText.toLowerCase().includes(q)
        } catch {
          // Seite kaputt/unlesbar — einfach überspringen statt die ganze Suche abzubrechen.
        }
        if (!titleMatch && !bodyMatch) return null
        return {
          file: ref.file,
          title: ref.title,
          space,
          notebook,
          section: trail,
          snippet: bodyMatch ? snippetAround(bodyText, q) : ''
        }
      })
    )
  ).filter((hit): hit is SearchHit => hit != null)

  hits.sort((a, b) => Number(b.title.toLowerCase().includes(q)) - Number(a.title.toLowerCase().includes(q)))
  return hits.slice(0, MAX_HITS)
}
