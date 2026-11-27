import { promises as fs } from 'node:fs'
import { basename, dirname, join, sep } from 'node:path'
import { monotonicFactory } from 'ulid'
import type { Stroke } from '../shared/types.js'

/**
 * Striche einer Seite in Häppchen-Dateien statt in der Seitendatei.
 *
 *   Abschnitt/Seite.page.json                     Text, Bilder, Formen … (klein)
 *   Abschnitt/.strokes/<Seiten-ID>/<ULID>-<Gerät>.json   je bis zu CHUNK_LIMIT Striche
 *
 * Warum: Nextcloud lädt bei jeder Änderung die ganze Datei hoch. Mit allen Strichen in der
 * Seitendatei waren das bei einer vollgeschriebenen Seite mehrere MB nach jeder Schreibpause.
 * Jetzt landen neue Striche im kleinen offenen Häppchen dieses Geräts; volle Häppchen ändern
 * sich nur noch, wenn darin radiert oder verschoben wird.
 *
 * Zusammenspiel mehrerer Geräte:
 * - Jedes Gerät schreibt neue Striche nur in eigene Häppchen (Gerätekennung im Namen). Zwei Geräte
 *   kommen sich beim Schreiben deshalb nie in dieselbe Datei.
 * - Radieren/Verschieben ändert ein fremdes Häppchen. Hat es sich seit dem Laden auf der Platte
 *   geändert, wird es neu gelesen und nur die eigenen Änderungen werden darauf angewendet.
 *
 * Alte Seiten (Striche noch in der Seitendatei) werden genauso gelesen. Beim nächsten Speichern
 * wandern ihre Striche in Häppchen, die Seitendatei behält `strokes: []`. Eine ältere App-Version
 * sieht dann zwar keine Tinte, kann aber nichts davon löschen: sie kennt die Häppchen nicht.
 * Striche, die sie trotzdem in die Seitendatei schreibt, werden beim Lesen dazugenommen.
 */

export const STROKES_DIR = '.strokes'
const CHUNK_LIMIT = 250
const CHUNK_VERSION = 1
/** Fortlaufend auch innerhalb derselben Millisekunde — die Namen bestimmen die Reihenfolge der Striche. */
const ulid = monotonicFactory()

interface ChunkFile {
  v: number
  strokes: Stroke[]
}

interface Chunk {
  name: string
  strokes: Stroke[]
  /** mtime beim letzten Lesen/Schreiben; null = existiert noch nicht auf der Platte. */
  mtimeMs: number | null
}

interface InkState {
  dir: string
  /** Seitendatei, zu der die Häppchen zuletzt gehörten — für den Dateiwächter. */
  page: string
  chunks: Map<string, Chunk>
  owner: Map<string, string>
  open: string | null
  /** Striche, die noch in der Seitendatei stehen und beim nächsten Speichern umziehen. */
  legacy: Stroke[]
}

interface Hooks {
  ensureLocal: (path: string) => Promise<void>
}

let device = 'dev'
let hooks: Hooks = { ensureLocal: async () => undefined }
const states = new Map<string, InkState>()
/** Nur die zuletzt benutzten Seiten merken — die Suche liest jede Seite, das wären sonst alle. */
const MAX_STATES = 24

/** Häppchen-Ordner → Seitendatei, für den Dateiwächter. Nur Pfade, deshalb ohne Obergrenze. */
const pageOfDir = new Map<string, string>()

function remember(state: InkState): void {
  pageOfDir.set(state.dir, state.page)
  states.delete(state.dir)
  states.set(state.dir, state)
  while (states.size > MAX_STATES) states.delete(states.keys().next().value as string)
}

function recall(dir: string): InkState | undefined {
  const state = states.get(dir)
  if (state) remember(state)
  return state
}
const queues = new Map<string, Promise<unknown>>()

export function configureInk(next: Partial<Hooks> & { device?: string }): void {
  if (next.device) device = next.device.replace(/[^a-z0-9]/gi, '').slice(0, 12) || 'dev'
  hooks = { ...hooks, ...next }
}

/** Die ID stammt aus einer Datei, die über Nextcloud kommt — nichts Pfadartiges durchlassen. */
function safeId(id: string): string {
  return id.replace(/[^A-Za-z0-9_-]/g, '_').slice(0, 64) || 'page'
}

export function strokesDir(pageAbs: string, pageId: string): string {
  return join(dirname(pageAbs), STROKES_DIR, safeId(pageId))
}

/** Hintereinander statt gleichzeitig: Autosave und Assistent dürfen sich nicht überholen. */
function serial<T>(key: string, task: () => Promise<T>): Promise<T> {
  const prev = queues.get(key) ?? Promise.resolve()
  const next = prev.then(task, task)
  queues.set(
    key,
    next.catch(() => undefined)
  )
  return next
}

async function writeAtomic(path: string, data: string): Promise<void> {
  const tmp = `${path}.tmp-${process.pid}-${Date.now()}`
  await fs.writeFile(tmp, data, 'utf8')
  await fs.rename(tmp, path)
}

async function mtimeOf(path: string): Promise<number | null> {
  try {
    return (await fs.stat(path)).mtimeMs
  } catch {
    return null
  }
}

async function readChunk(path: string): Promise<Chunk | null> {
  try {
    await hooks.ensureLocal(path).catch(() => undefined)
    const [raw, mtimeMs] = await Promise.all([fs.readFile(path, 'utf8'), mtimeOf(path)])
    const data = JSON.parse(raw) as ChunkFile
    if (!Array.isArray(data.strokes)) return null
    return { name: basename(path), strokes: data.strokes.filter(validStroke), mtimeMs }
  } catch {
    return null
  }
}

function validStroke(s: unknown): s is Stroke {
  const st = s as Stroke
  return !!st && typeof st.id === 'string' && Array.isArray(st.points) && Array.isArray(st.bbox)
}

function isChunkName(name: string): boolean {
  return name.endsWith('.json') && !name.includes('.tmp-')
}

async function load(dir: string, page: string, inline: Stroke[]): Promise<InkState> {
  let names: string[] = []
  try {
    names = await fs.readdir(dir)
  } catch {
    names = []
  }
  // Noch nicht heruntergeladene Nextcloud-Häppchen heissen <Name>.json.nextcloud.
  const wanted = new Set<string>()
  for (const n of names) {
    if (isChunkName(n)) wanted.add(n)
    else if (n.endsWith('.json.nextcloud')) wanted.add(n.slice(0, -'.nextcloud'.length))
  }
  const ordered = [...wanted].sort()
  const loaded = await Promise.all(ordered.map((n) => readChunk(join(dir, n))))

  const state: InkState = { dir, page, chunks: new Map(), owner: new Map(), open: null, legacy: [] }
  for (const chunk of loaded) {
    if (!chunk) continue
    state.chunks.set(chunk.name, chunk)
    for (const s of chunk.strokes) state.owner.set(s.id, chunk.name)
  }
  // Weiterschreiben im letzten eigenen, noch nicht vollen Häppchen — sonst entstünde bei jedem
  // Öffnen der Seite eine neue kleine Datei.
  for (const chunk of state.chunks.values()) {
    if (chunk.name.endsWith(`-${device}.json`) && chunk.strokes.length < CHUNK_LIMIT) state.open = chunk.name
  }
  state.legacy = inline.filter((s) => validStroke(s) && !state.owner.has(s.id))
  remember(state)
  return state
}

function allStrokes(state: InkState): Stroke[] {
  const out = [...state.legacy]
  for (const chunk of state.chunks.values()) out.push(...chunk.strokes)
  return out
}

/**
 * Alle Striche einer Seite: die (alten) aus der Seitendatei und die aus den Häppchen.
 * Merkt sich den Stand für das nächste Speichern.
 */
export function readStrokes(pageAbs: string, pageId: string, inline: Stroke[]): Promise<Stroke[]> {
  const dir = strokesDir(pageAbs, pageId)
  return serial(dir, async () => allStrokes(await load(dir, pageAbs, inline)))
}

/** Ob für diese Seite schon ein Stand bekannt ist (sonst muss die Seitendatei gelesen werden). */
export function hasState(pageAbs: string, pageId: string): boolean {
  return states.has(strokesDir(pageAbs, pageId))
}

function sameStroke(a: Stroke, b: Stroke): boolean {
  if (a === b) return true
  if (a.tool !== b.tool || a.color !== b.color || a.size !== b.size) return false
  if (a.points.length !== b.points.length) return false
  for (let i = 0; i < a.points.length; i++) if (a.points[i] !== b.points[i]) return false
  return true
}

/** Unterschied zwischen dem bekannten Stand und einer vollständigen Strichliste. */
export async function diffStrokes(
  pageAbs: string,
  pageId: string,
  inline: Stroke[],
  next: Stroke[]
): Promise<{ upserts: Stroke[]; removes: string[] }> {
  const dir = strokesDir(pageAbs, pageId)
  const state = recall(dir) ?? (await serial(dir, () => load(dir, pageAbs, inline)))
  const known = new Map(allStrokes(state).map((s) => [s.id, s]))
  const upserts = next.filter((s) => {
    const prev = known.get(s.id)
    return !prev || !sameStroke(prev, s)
  })
  const ids = new Set(next.map((s) => s.id))
  const removes = [...known.keys()].filter((id) => !ids.has(id))
  return { upserts, removes }
}

interface ChunkOps {
  remove: Set<string>
  replace: Map<string, Stroke>
  append: Stroke[]
}

function applyOps(base: Stroke[], ops: ChunkOps): Stroke[] {
  const present = new Set<string>()
  const out: Stroke[] = []
  for (const s of base) {
    if (ops.remove.has(s.id)) continue
    out.push(ops.replace.get(s.id) ?? s)
    present.add(s.id)
  }
  // Ein zu ersetzender Strich, der hier (noch) fehlt — etwa nach einem abgebrochenen Schreiben —
  // geht nicht verloren, sondern wird angehängt.
  for (const s of [...ops.replace.values(), ...ops.append]) {
    if (present.has(s.id) || ops.remove.has(s.id)) continue
    out.push(s)
    present.add(s.id)
  }
  return out
}

/**
 * Schreibt Änderungen an den Strichen: neue/geänderte (`upserts`) und gelöschte (`removes`).
 * Liefert die geschriebenen Dateien (absolut), damit der Dateiwächter sie als eigene erkennt.
 */
export function writeStrokes(
  pageAbs: string,
  pageId: string,
  upserts: Stroke[],
  removes: string[],
  inline: () => Promise<Stroke[]>
): Promise<string[]> {
  const dir = strokesDir(pageAbs, pageId)
  return serial(dir, async () => {
    const state = recall(dir) ?? (await load(dir, pageAbs, await inline()))
    state.page = pageAbs
    pageOfDir.set(dir, pageAbs)
    const ops = new Map<string, ChunkOps>()
    const opsFor = (name: string): ChunkOps => {
      let o = ops.get(name)
      if (!o) {
        o = { remove: new Set(), replace: new Map(), append: [] }
        ops.set(name, o)
      }
      return o
    }
    const sizeOf = (name: string): number =>
      (state.chunks.get(name)?.strokes.length ?? 0) + (ops.get(name)?.append.length ?? 0)
    const append = (s: Stroke): void => {
      if (!state.open || sizeOf(state.open) >= CHUNK_LIMIT) {
        state.open = `${ulid()}-${device}.json`
        state.chunks.set(state.open, { name: state.open, strokes: [], mtimeMs: null })
      }
      opsFor(state.open).append.push(s)
      state.owner.set(s.id, state.open)
    }

    const removed = new Set(removes)
    const upserted = new Map(upserts.map((s) => [s.id, s]))

    // Alte Striche aus der Seitendatei umziehen — in ihrer Reihenfolge, vor allem Neuen.
    const legacy = state.legacy
    for (const s of legacy) {
      if (removed.has(s.id)) continue
      append(upserted.get(s.id) ?? s)
      upserted.delete(s.id)
    }

    for (const id of removed) {
      const name = state.owner.get(id)
      if (name) opsFor(name).remove.add(id)
    }
    for (const s of upserted.values()) {
      if (removed.has(s.id)) continue
      const name = state.owner.get(s.id)
      if (name) opsFor(name).replace.set(s.id, s)
      else append(s)
    }

    if (!ops.size) {
      state.legacy = []
      return []
    }
    await fs.mkdir(dir, { recursive: true })
    const written: string[] = []
    for (const [name, o] of ops) {
      const chunk = state.chunks.get(name)!
      const path = join(dir, name)
      let base = chunk.strokes
      // Von einem anderen Gerät inzwischen geändert? Dann dessen Stand nehmen und nur die eigenen
      // Änderungen darauf anwenden, statt seine zu überschreiben.
      const onDisk = await mtimeOf(path)
      if (onDisk !== null && onDisk !== chunk.mtimeMs) {
        const fresh = await readChunk(path)
        if (fresh) base = fresh.strokes
      }
      const strokes = applyOps(base, o)
      await writeAtomic(path, JSON.stringify({ v: CHUNK_VERSION, strokes } satisfies ChunkFile))
      chunk.strokes = strokes
      chunk.mtimeMs = await mtimeOf(path)
      for (const s of strokes) state.owner.set(s.id, name)
      for (const id of o.remove) if (state.owner.get(id) === name) state.owner.delete(id)
      written.push(path)
    }
    state.legacy = []
    return written
  })
}

/** Liegt die Datei in einem Häppchen-Ordner? Dann die Seite dazu, sofern bekannt. */
export function pageForChunk(absPath: string): string | null {
  const marker = `${sep}${STROKES_DIR}${sep}`
  if (!absPath.includes(marker)) return null
  const dir = dirname(absPath)
  return pageOfDir.get(dir) ?? null
}

export function isInStrokesDir(absPath: string): boolean {
  return absPath.includes(`${sep}${STROKES_DIR}${sep}`) || absPath.endsWith(`${sep}${STROKES_DIR}`)
}

/** Den gemerkten Stand vergessen (Seite umgezogen, gelöscht, von aussen geändert). */
export function forgetInk(pageAbs: string, pageId: string): void {
  states.delete(strokesDir(pageAbs, pageId))
}

async function moveDir(from: string, to: string, keepSource: boolean): Promise<void> {
  await fs.mkdir(dirname(to), { recursive: true })
  const targetExists = await mtimeOf(to)
  if (!keepSource && targetExists === null) {
    try {
      await fs.rename(from, to)
      return
    } catch (err) {
      if ((err as NodeJS.ErrnoException).code !== 'EXDEV') throw err
    }
  }
  // Über Dateisystemgrenzen, in einen schon vorhandenen Ordner oder als Kopie: Datei für Datei.
  await fs.mkdir(to, { recursive: true })
  for (const name of await fs.readdir(from)) {
    const dest = join(to, name)
    if ((await mtimeOf(dest)) === null) await fs.copyFile(join(from, name), dest)
  }
  if (!keepSource) await fs.rm(from, { recursive: true, force: true })
}

/**
 * Häppchen mitnehmen, wenn die Seite in einen anderen Ordner zieht (anderer Abschnitt,
 * Papierkorb, zurück aus dem Papierkorb). `share`: eine andere Seite im alten Ordner hat dieselbe
 * ID (z. B. eine Nextcloud-Konfliktkopie) — dann kopieren statt wegnehmen.
 */
export async function moveStrokes(
  fromPage: string,
  toPage: string,
  pageId: string,
  share = false
): Promise<void> {
  const from = strokesDir(fromPage, pageId)
  const to = strokesDir(toPage, pageId)
  if (from === to) return
  if ((await mtimeOf(from)) === null) return
  await moveDir(from, to, share)
  states.delete(from)
  states.delete(to)
  pageOfDir.delete(from)
}

/** Die Seiten-ID aus dem Anfang einer Seitendatei — ohne eine alte, riesige Datei ganz zu parsen. */
export async function peekPageId(pageAbs: string): Promise<string | null> {
  let handle: fs.FileHandle | null = null
  try {
    handle = await fs.open(pageAbs, 'r')
    const buf = Buffer.alloc(1024)
    const { bytesRead } = await handle.read(buf, 0, buf.length, 0)
    const m = /"id"\s*:\s*"([^"]+)"/.exec(buf.subarray(0, bytesRead).toString('utf8'))
    return m ? m[1] : null
  } catch {
    return null
  } finally {
    await handle?.close()
  }
}
