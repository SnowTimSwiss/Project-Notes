import type { AiProfile, InkCache, InkTranscript, Page } from '../../shared/types.js'
import { groupInk, type InkBlock } from '../../shared/inkgroup.js'
import { activeProfile } from '../settings.js'
import * as vault from '../vault.js'
import { providerFor } from './provider.js'
import type { Provider } from './providers/types.js'
import type { ToolContext } from './tools.js'

/**
 * Handschrift → Text, einmal und dann gemerkt.
 *
 * Der Assistent hat mit `view_page` ohnehin ein Auge; diese Abkürzung gibt es, damit nicht jede
 * Frage zu einer beschriebenen Seite ein Bild kostet. Ein Block wird nur dann durchs Vision-Modell
 * geschickt, wenn sein Hash nicht mehr zu dem im Sidecar passt — also wenn sich genau diese
 * Striche seit der letzten Transkription geändert haben. Alles andere kommt aus `<Seite>.ink.json`.
 */

/**
 * Wie viele *neue* Blöcke ein einzelner read_ink-Aufruf höchstens durchs Vision-Modell schickt.
 * Eine dicht beschriebene Seite kann Dutzende Blöcke haben; ohne Deckel würde eine harmlose Frage
 * minutenlang rechnen. Der Rest wird beim nächsten Aufruf nachgeholt — das Gemerkte bleibt ja.
 */
const MAX_NEW_PER_CALL = 12

const PROMPT_TEXT = [
  'Auf dem Bild ist ein Ausschnitt einer handschriftlichen Notiz, nur die Tinte, ohne Hintergrund.',
  'Gib den Inhalt wieder. Halte dich genau an folgendes Format, ohne weitere Worte:',
  'Erste Zeile: TEXT   wenn es lesbare Schrift ist,',
  '             ZEICHNUNG   wenn es eine Skizze, ein Diagramm oder ein Bild ist.',
  'Danach: bei TEXT die abgeschriebenen Worte, Zeilenumbrüche beibehalten.',
  '        bei ZEICHNUNG ein bis zwei Sätze, was zu sehen ist.',
  'Rate nicht: was du nicht entziffern kannst, schreibst du als […].'
].join('\n')

function parseTranscript(raw: string): { kind: 'text' | 'drawing'; text: string } {
  const trimmed = raw.trim()
  const [first, ...rest] = trimmed.split('\n')
  const head = first.trim().toUpperCase()
  if (head.startsWith('ZEICHNUNG') || head.startsWith('DRAWING')) {
    return { kind: 'drawing', text: rest.join('\n').trim() || trimmed }
  }
  if (head.startsWith('TEXT')) {
    return { kind: 'text', text: rest.join('\n').trim() }
  }
  // Modell hat sich nicht ans Format gehalten — lieber alles als Text nehmen als nichts.
  return { kind: 'text', text: trimmed }
}

export interface TranscriptResult {
  transcripts: Map<string, InkTranscript>
  /** Blöcke, die diesmal nicht mehr drankamen (Deckel oder Abbruch). */
  deferred: string[]
}

/**
 * Sorgt dafür, dass für die verlangten Blöcke eine gültige Transkription vorliegt, und gibt sie
 * zurück. Schreibt den Sidecar nur, wenn sich wirklich etwas geändert hat.
 */
export async function ensureTranscripts(
  file: string,
  page: Page,
  ctx: ToolContext,
  only?: string[]
): Promise<TranscriptResult> {
  const blocks = groupInk(page.strokes)
  const cache = await vault.readInk(file)
  const byHash = new Map(cache.blocks.map((b) => [b.hash, b]))

  const wanted: InkBlock[] = only?.length
    ? blocks.filter((b) => only.includes(b.handle))
    : blocks

  const result = new Map<string, InkTranscript>()
  const fresh: InkTranscript[] = []
  const deferred: string[] = []
  let cfg: AiProfile | null = null
  let provider: Provider | null = null

  for (const block of wanted) {
    const hit = byHash.get(block.hash)
    if (hit) {
      // Das Kürzel kann sich verschoben haben (davor kam ein Block dazu), der Inhalt nicht.
      result.set(block.handle, { ...hit, handle: block.handle, bbox: block.bbox })
      continue
    }
    if (ctx.signal.aborted || fresh.length >= MAX_NEW_PER_CALL) {
      deferred.push(block.handle)
      continue
    }

    cfg ??= await activeProfile()
    provider ??= providerFor(cfg)

    // Nur die Tinte dieses Blocks rastern — ohne Textblöcke und Linien darunter liest ein
    // Vision-Modell Handschrift deutlich zuverlässiger.
    const image = await ctx.invokeRenderer<string>('raster', {
      file,
      region: block.bbox,
      inkOnly: true,
      maxEdge: 900
    })

    const answer = await provider.chat({
      model: cfg.visionModel || cfg.model,
      messages: [{ role: 'user', content: PROMPT_TEXT, images: [{ data: image, mime: 'image/png' }] }],
      signal: ctx.signal
    })

    const parsed = parseTranscript(answer.content)
    const entry: InkTranscript = {
      handle: block.handle,
      hash: block.hash,
      bbox: block.bbox,
      kind: parsed.kind,
      text: parsed.text,
      model: cfg.visionModel || cfg.model,
      at: new Date().toISOString()
    }
    result.set(block.handle, entry)
    fresh.push(entry)
  }

  if (fresh.length) {
    // Veraltete Einträge fallen dabei heraus: behalten wird, was noch zu einem echten Block
    // gehört, plus das eben Erkannte. Sonst wüchse der Sidecar mit jeder Korrektur weiter.
    const live = new Set(blocks.map((b) => b.hash))
    const kept = cache.blocks.filter((b) => live.has(b.hash) && !fresh.some((f) => f.hash === b.hash))
    const next: InkCache = { v: 1, blocks: [...kept, ...fresh] }
    await vault.writeInk(file, next)
  }

  return { transcripts: result, deferred }
}

/**
 * Transkriptionen ohne Modellaufruf — nur das, was schon im Sidecar steht. Dafür da, dass
 * read_page und die Volltextsuche Handschrift zeigen können, ohne dabei heimlich ein Vision-
 * Modell anzuwerfen.
 */
export async function cachedTranscripts(file: string, page: Page): Promise<Map<string, string>> {
  const cache = await vault.readInk(file).catch(() => null)
  if (!cache?.blocks.length) return new Map()
  const byHash = new Map(cache.blocks.map((b) => [b.hash, b]))
  const out = new Map<string, string>()
  for (const block of groupInk(page.strokes)) {
    const hit = byHash.get(block.hash)
    if (hit?.text) out.set(block.handle, hit.text)
  }
  return out
}
