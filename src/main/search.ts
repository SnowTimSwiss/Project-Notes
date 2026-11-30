import { promises as fs } from 'node:fs'
import { dirname, join } from 'node:path'
import { absPath, readPage, readTree } from './vault.js'
import { INK_SUFFIX, PAGE_SUFFIX } from '../shared/types.js'
import { STROKES_DIR } from './inkstore.js'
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

/**
 * Vergleichsform eines Wortes: klein, ohne Akzente, ä/ae, ö/oe, ü/ue und ß/ss gleich. Beide Seiten
 * gehen durch dieselbe Faltung, deshalb findet „Mueller" auch „Müller" und umgekehrt.
 */
export function fold(word: string): string {
  return word
    .toLowerCase()
    .normalize('NFD')
    .replace(/[\u0300-\u036f]/g, '')
    .replace(/ß/g, 'ss')
    .replace(/ae/g, 'a')
    .replace(/oe/g, 'o')
    .replace(/ue/g, 'u')
}

const WORD = /[\p{L}\p{N}]+/gu

interface Word {
  folded: string
  start: number
}

function words(text: string): Word[] {
  const out: Word[] = []
  for (const m of text.matchAll(WORD)) out.push({ folded: fold(m[0]), start: m.index ?? 0 })
  return out
}

/** Höchstens `max` Tippfehler (Einfügen, Löschen, Ersetzen) zwischen a und b? */
export function withinEdits(a: string, b: string, max: number): boolean {
  if (Math.abs(a.length - b.length) > max) return false
  let prev = Array.from({ length: b.length + 1 }, (_, j) => j)
  for (let i = 1; i <= a.length; i++) {
    const cur = [i]
    let rowMin = i
    for (let j = 1; j <= b.length; j++) {
      cur[j] = Math.min(prev[j] + 1, cur[j - 1] + 1, prev[j - 1] + (a[i - 1] === b[j - 1] ? 0 : 1))
      rowMin = Math.min(rowMin, cur[j])
    }
    if (rowMin > max) return false
    prev = cur
  }
  return prev[b.length] <= max
}

function allowedEdits(token: string): number {
  return token.length >= 8 ? 2 : token.length >= 5 ? 1 : 0
}

interface TokenMatch {
  score: number
  /** Position im Originaltext für den Ausschnitt; -1 = nur im Titel. */
  at: number
}

/** Wie gut passt ein Suchwort zu einer Wortliste? Ganzes Wort > Wortanfang > Teil > Tippfehler. */
function matchToken(token: string, list: Word[]): TokenMatch | null {
  let best: TokenMatch | null = null
  const consider = (score: number, at: number): void => {
    if (!best || score > best.score) best = { score, at }
  }
  for (const w of list) {
    if (w.folded === token) consider(3, w.start)
    else if (w.folded.startsWith(token)) consider(2, w.start)
    else if (token.length >= 3 && w.folded.includes(token)) consider(1, w.start)
    if (best && (best as TokenMatch).score === 3) return best
  }
  if (best) return best
  const edits = allowedEdits(token)
  if (!edits) return null
  for (const w of list) {
    if (w.folded.length >= token.length - edits && withinEdits(token, w.folded.slice(0, token.length + edits), edits)) {
      return { score: 0.6, at: w.start }
    }
  }
  return null
}

/**
 * Bewertet eine Seite für die Suchwörter. Alle Wörter müssen vorkommen (bei drei und mehr reichen
 * gut die Hälfte), im Titel zählen sie mehr. null = kein Treffer.
 */
export function scorePage(
  tokens: string[],
  title: string,
  body: string
): { score: number; at: number } | null {
  const titleWords = words(title)
  const bodyWords = words(body)
  let score = 0
  let matched = 0
  let at = -1
  for (const token of tokens) {
    const inTitle = matchToken(token, titleWords)
    const inBody = matchToken(token, bodyWords)
    if (!inTitle && !inBody) continue
    matched++
    score += (inTitle ? inTitle.score * 2.5 : 0) + (inBody ? inBody.score : 0)
    if (inBody && at < 0) at = inBody.at
  }
  const needed = tokens.length >= 3 ? Math.ceil(tokens.length * 0.6) : tokens.length
  if (matched < needed) return null
  // Wer alle Wörter hat, steht vor dem, der nur die meisten hat.
  return { score: score + (matched === tokens.length ? 10 : 0), at }
}

/**
 * Durchsuchbarer Text je Seite, solange sich nichts daran geändert hat. Vorher las jede Suche
 * (bei jedem Tastendruck) alle Seiten samt allen Strich-Häppchen neu ein und parste sie — bei
 * vielen vollgeschriebenen Seiten spürbar. Jetzt reichen ein paar stat()-Aufrufe pro Seite.
 */
interface CachedText {
  key: string
  pageId: string | undefined
  text: string
}
const textCache = new Map<string, CachedText>()

const mtime = (path: string): Promise<number> => fs.stat(path).then((s) => s.mtimeMs, () => 0)

/**
 * Fingerabdruck einer Seite: die Seitendatei, der Sidecar mit den Handschrift-Transkripten und der
 * Ordner ihrer Strich-Häppchen. Häppchen werden atomar per rename() geschrieben, dabei ändert
 * sich die mtime des Ordners mit.
 */
function strokesMtime(file: string, pageId: string | undefined): Promise<number> {
  return pageId ? mtime(join(dirname(absPath(file)), STROKES_DIR, pageId)) : Promise.resolve(0)
}

async function fingerprint(file: string, pageId: string | undefined): Promise<string> {
  const path = absPath(file)
  const base = path.slice(0, -PAGE_SUFFIX.length)
  const parts = await Promise.all([mtime(path), mtime(`${base}${INK_SUFFIX}`), strokesMtime(file, pageId)])
  return parts.join(':')
}

async function pageText(file: string): Promise<string> {
  const cached = textCache.get(file)
  // Fingerabdruck VOR dem Lesen: ändert sich die Seite währenddessen, passt er beim nächsten Mal
  // nicht mehr, und es wird neu gelesen — statt einen veralteten Text für aktuell zu halten.
  const key = await fingerprint(file, cached?.pageId)
  if (cached && cached.key === key) return cached.text

  const loaded = await readPage(file)
  const elementText = loaded.page.elements
    .map((e) =>
      e.kind === 'text' ? stripHtml(e.html) : e.kind === 'table' ? e.rows.flat().map(stripHtml).join(' ') : ''
    )
    .join(' ')
  // Handschrift zählt mit, soweit sie schon transkribiert ist — dieselbe Sidecar-Datei,
  // die auch der Assistent füllt. Ohne Modellaufruf: die Suche soll schnell bleiben.
  const inkText = [...(await cachedTranscripts(file, loaded.page)).values()].join(' ')
  const text = inkText ? `${elementText} ${inkText}` : elementText
  // War die Seiten-ID vorher unbekannt, fehlt im Schlüssel noch der Strich-Ordner: jetzt ergänzen
  // (Seitendatei und Sidecar bleiben beim Stand von vor dem Lesen).
  const fullKey =
    cached?.pageId === loaded.page.id ? key : `${key.slice(0, key.lastIndexOf(':'))}:${await strokesMtime(file, loaded.page.id)}`
  textCache.set(file, { key: fullKey, pageId: loaded.page.id, text })
  return text
}

function snippetAt(text: string, at: number): string {
  text = text.replace(/\s+/g, ' ')
  if (at < 0) return text.slice(0, 90)
  const start = Math.max(0, at - 30)
  const end = Math.min(text.length, at + 90)
  return (start > 0 ? '…' : '') + text.slice(start, end) + (end < text.length ? '…' : '')
}

/**
 * Füllt den Text-Cache im Hintergrund, damit schon die erste Suche nach dem Start schnell ist.
 * Seite für Seite nacheinander und mit kleinen Pausen — der Start soll davon nichts merken.
 */
export async function warmSearchCache(): Promise<void> {
  const tree = await readTree().catch(() => null)
  if (!tree) return
  for (const nb of tree.notebooks) {
    for (const { section } of flattenSections(nb.sections)) {
      for (const ref of section.pages) {
        await pageText(ref.file).catch(() => undefined)
        await new Promise((r) => setTimeout(r, 5))
      }
    }
  }
}

export async function searchVault(
  query: string,
  opts: { scope?: string; limit?: number } = {}
): Promise<SearchHit[]> {
  const tokens = [...new Set((query.match(WORD) ?? []).map(fold))]
  if (!tokens.length) return []

  const tree = await readTree()

  const refs = tree.notebooks.flatMap((nb) =>
    // Flach durch alle Ebenen: ein Treffer in einer Untergruppe darf nicht unsichtbar bleiben.
    flattenSections(nb.sections).flatMap(({ section: sec, trail }) =>
      sec.pages.map((ref) => ({ ref, space: nb.spaceName, notebook: nb.name, trail }))
    )
  )

  const scoped = opts.scope ? refs.filter(({ ref }) => ref.file.startsWith(opts.scope!)) : refs

  const hits = (
    await Promise.all(
      scoped.map(async ({ ref, space, notebook, trail }): Promise<(SearchHit & { score: number }) | null> => {
        let bodyText = ''
        try {
          bodyText = await pageText(ref.file)
        } catch {
          // Seite kaputt/unlesbar — nur noch der Titel zählt.
        }
        const result = scorePage(tokens, ref.title, bodyText)
        if (!result) return null
        return {
          score: result.score,
          file: ref.file,
          title: ref.title,
          space,
          notebook,
          section: trail,
          snippet: result.at >= 0 ? snippetAt(bodyText, result.at) : ''
        }
      })
    )
  ).filter((hit): hit is SearchHit & { score: number } => hit != null)

  hits.sort((a, b) => b.score - a.score)
  return hits.slice(0, opts.limit ?? MAX_HITS).map(({ score: _score, ...hit }) => {
    void _score
    return hit
  })
}
