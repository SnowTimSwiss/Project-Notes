import { createHash } from 'node:crypto'
import { promises as fs } from 'node:fs'
import { basename, dirname, join, relative, resolve, sep } from 'node:path'
import { ulid } from 'ulid'
import {
  INK_SUFFIX,
  PAGE_SUFFIX,
  SCHEMA_VERSION,
  type InkCache,
  type LoadedPage,
  type NotebookNode,
  type Page,
  type SaveResult,
  type SectionNode,
  type SpaceInfo,
  type Stroke,
  type VaultTree
} from '../shared/types.js'
import { PLACEHOLDER_SUFFIX, ensureLocal, hydrate } from './placeholders.js'
import {
  configureInk,
  diffStrokes,
  forgetInk,
  moveStrokes,
  peekPageId,
  readStrokes,
  writeStrokes
} from './inkstore.js'
import type { PageDelta } from '../shared/types.js'

configureInk({ ensureLocal: (path) => ensureLocal(path, 10_000) })

/** Gerätekennung für die Strich-Häppchen (siehe inkstore.ts). */
export function setDeviceTag(tag: string): void {
  configureInk({ device: tag })
}

const TRASH_DIR = '.trash'

/* ---------- Speicherorte ----------
 *
 * Ein Vault ist kein einzelner Ordner mehr, sondern eine Liste von Speicherorten (Nextcloud,
 * Firmenserver, lokal …). Jeder Vault-Pfad beginnt mit der Kennung des Speicherorts:
 *
 *   01J8…/Mathe/Analysis/Ableitungen.page.json
 *
 * Die Kennung ist eine ULID aus den Einstellungen und existiert nur im Vault-Pfad, nicht auf der
 * Platte. Auf der Platte liegt weiter genau dieselbe Struktur wie früher — Notizbuch, Abschnitt,
 * Seite — innerhalb des Ordners des Speicherorts. Dadurch bleibt jede Seite auch ohne Programm
 * lesbar, und ein bestehender Ordner wird ein einzelner Speicherort, ohne dass sich etwas ändert.
 */

export interface SpaceEntry {
  id: string
  name: string
  path: string
}

interface Space extends SpaceEntry {
  available: boolean
}

/** In der Reihenfolge der Einstellungen — so erscheinen die Notizbücher gruppiert. */
let spaces: Space[] = []

async function isDir(path: string): Promise<boolean> {
  try {
    return (await fs.stat(path)).isDirectory()
  } catch {
    return false
  }
}

/** Setzt die bekannten Speicherorte. Nicht erreichbare bleiben in der Liste, werden aber übergangen. */
export async function configureSpaces(entries: SpaceEntry[]): Promise<void> {
  spaces = await Promise.all(
    entries.map(async (entry) => {
      const path = resolve(entry.path)
      return { ...entry, path, available: await isDir(path) }
    })
  )
}

/** Aktueller Stand aller Speicherorte. Prüft die Erreichbarkeit neu, weil ein Mount jederzeit kommt oder geht. */
export async function spaceInfos(): Promise<SpaceInfo[]> {
  await Promise.all(spaces.map(async (s) => (s.available = await isDir(s.path))))
  return spaces.map(({ id, name, path, available }) => ({ id, name, path, available }))
}

/** Ordner der erreichbaren Speicherorte — damit der Dateiwächter jeden einzeln beobachtet. */
export function reachableSpaces(): { id: string; root: string }[] {
  return spaces.filter((s) => s.available).map((s) => ({ id: s.id, root: s.path }))
}

/**
 * Zerlegt einen Vault-Pfad in Speicherort und Rest. Ein Speicherort, der gerade fehlt, wird mit
 * einer klaren Meldung abgewiesen — statt still einen Ordner an der falschen Stelle anzulegen.
 */
function locate(relPath: string): { space: Space; rest: string } {
  const [id, ...parts] = relPath.split('/')
  const space = spaces.find((s) => s.id === id)
  if (!space) throw new Error(`Unbekannter Speicherort: ${relPath}`)
  if (!space.available) throw new Error(`Der Speicherort „${space.name}“ ist gerade nicht erreichbar.`)
  return { space, rest: parts.join('/') }
}

/** Wandelt einen Vault-Pfad in einen absoluten um und verhindert Ausbrüche aus dem Speicherort. */
function abs(relPath: string): string {
  const { space, rest } = locate(relPath)
  const target = resolve(space.path, rest)
  if (target !== space.path && !target.startsWith(space.path + sep)) {
    throw new Error(`Der Pfad liegt ausserhalb des Speicherorts: ${relPath}`)
  }
  return target
}

/** Absoluter Pfad zu einer Vault-Datei — für den Dateiwächter und das Anlage-Protokoll. */
export function absPath(relPath: string): string {
  return abs(relPath)
}

/** Vault-Pfad zu einem absoluten Pfad; der Speicherort wird über den längsten Ordner-Präfix gefunden. */
function rel(absolute: string): string {
  const space = spaces.find((s) => absolute === s.path || absolute.startsWith(s.path + sep))
  if (!space) throw new Error(`Der Pfad liegt in keinem Speicherort: ${absolute}`)
  const inside = relative(space.path, absolute).split(sep).filter(Boolean)
  return [space.id, ...inside].join('/')
}

function sanitizeName(name: string): string {
  const cleaned = name
    .replace(/[\x00-\x1f\x7f/\\]/g, ' ')
    .replace(/\s+/g, ' ')
    .replace(/^[.\s]+/, '')
    .trim()
    .slice(0, 120)
  return cleaned || 'Ohne Titel'
}

async function exists(path: string): Promise<boolean> {
  try {
    await fs.access(path)
    return true
  } catch {
    return false
  }
}

/** Hängt " 2", " 3" … an, bis der Name frei ist. */
async function uniquePath(dir: string, base: string, suffix: string): Promise<string> {
  let candidate = join(dir, base + suffix)
  let n = 2
  while (await exists(candidate)) {
    candidate = join(dir, `${base} ${n}${suffix}`)
    n++
  }
  return candidate
}

async function writeAtomic(path: string, data: string): Promise<void> {
  const tmp = `${path}.tmp-${process.pid}-${Date.now()}`
  await fs.writeFile(tmp, data, 'utf8')
  await fs.rename(tmp, path)
}

async function readJson<T>(path: string): Promise<T | null> {
  try {
    return JSON.parse(await fs.readFile(path, 'utf8')) as T
  } catch {
    return null
  }
}

function orderBy(names: string[], order: string[] | undefined): string[] {
  if (!order?.length) return [...names].sort((a, b) => a.localeCompare(b, 'de'))
  const known = order.filter((n) => names.includes(n))
  const rest = names.filter((n) => !known.includes(n)).sort((a, b) => a.localeCompare(b, 'de'))
  return [...known, ...rest]
}

async function subdirs(dir: string): Promise<string[]> {
  const entries = await fs.readdir(dir, { withFileTypes: true })
  return entries
    .filter((e) => e.isDirectory() && !e.name.startsWith('.') && e.name !== 'assets')
    .map((e) => e.name)
}

/**
 * Richtet einen Ordner als Speicherort ein. Ein fehlender Ordner bleibt fehlend: wäre ein
 * Nextcloud-Mount gerade nicht da, würde mkdir sonst einen leeren Ordner an dieser Stelle anlegen.
 */
export async function initSpace(path: string): Promise<void> {
  if (!(await isDir(path))) return
  const meta = join(path, 'vault.json')
  if (!(await exists(meta))) {
    await writeAtomic(meta, JSON.stringify({ v: SCHEMA_VERSION, notebookOrder: [] }, null, 2))
  }
}

/**
 * Wie tief Abschnitte ineinander liegen dürfen. Ordner darunter werden nicht mehr gezeigt —
 * eine Navigationsleiste, die zum Dateibaum wird, hilft beim Mitschreiben niemandem.
 */
const MAX_SECTION_DEPTH = 3

async function readSection(dir: string, depth: number): Promise<SectionNode> {
  await ensureLocal(join(dir, '.section.json'), 5_000).catch(() => {})
  const meta = await readJson<{ pageOrder?: string[]; sectionOrder?: string[]; color?: string }>(
    join(dir, '.section.json')
  )
  const names = await fs.readdir(dir)
  // Noch nicht heruntergeladene Nextcloud-Seiten selbst anstossen; der Dateiwächter meldet sie,
  // sobald sie da sind, und der Baum lädt sich neu.
  for (const f of names) {
    if (f.endsWith(PAGE_SUFFIX + PLACEHOLDER_SUFFIX)) hydrate(join(dir, f))
  }
  const files = orderBy(
    names.filter((f) => f.endsWith(PAGE_SUFFIX)),
    meta?.pageOrder
  )

  // Alle Datei-Zugriffe eines Abschnitts parallel statt nacheinander stellen — auf lokalen
  // Platten kaum spürbar, aber über einen Netzwerk-Mount (Nextcloud/WebDAV via gvfs) oder
  // in der Flatpak-Sandbox macht das den Unterschied zwischen einer Wartezeit pro Datei und
  // einer Wartezeit für den ganzen Abschnitt.
  const pagesPromise = Promise.all(
    files.map(async (file) => {
      const stat = await fs.stat(join(dir, file))
      return {
        title: file.slice(0, -PAGE_SUFFIX.length),
        file: rel(join(dir, file)),
        modified: stat.mtimeMs
      }
    })
  )

  const sectionsPromise =
    depth < MAX_SECTION_DEPTH
      ? subdirs(dir).then((names) => {
          const ordered = orderBy(names, meta?.sectionOrder)
          return Promise.all(ordered.map((name) => readSection(join(dir, name), depth + 1)))
        })
      : Promise.resolve<SectionNode[]>([])

  const [pages, sections] = await Promise.all([pagesPromise, sectionsPromise])

  return { name: basename(dir), path: rel(dir), color: meta?.color, pages, sections }
}

/** Die Notizbücher eines Speicherorts, in der dort gespeicherten Reihenfolge. */
async function readSpaceNotebooks(space: Space): Promise<NotebookNode[]> {
  await ensureLocal(join(space.path, 'vault.json'), 5_000).catch(() => {})
  const vaultMeta = await readJson<{ notebookOrder?: string[] }>(join(space.path, 'vault.json'))
  // Ein Speicherort, der beim Lesen plötzlich wegbricht, soll die anderen nicht mitreissen.
  const notebookNames = orderBy(
    await subdirs(space.path).catch(() => []),
    vaultMeta?.notebookOrder
  )

  return Promise.all(
    notebookNames.map(async (nbName) => {
      const nbDir = join(space.path, nbName)
      await ensureLocal(join(nbDir, '.notebook.json'), 5_000).catch(() => {})
      const nbMeta = await readJson<{ sectionOrder?: string[]; color?: string }>(
        join(nbDir, '.notebook.json')
      )
      const sectionNames = orderBy(await subdirs(nbDir), nbMeta?.sectionOrder)
      const sections = await Promise.all(
        sectionNames.map((secName) => readSection(join(nbDir, secName), 1))
      )
      return {
        name: nbName,
        path: rel(nbDir),
        color: nbMeta?.color,
        spaceId: space.id,
        spaceName: space.name,
        sections
      }
    })
  )
}

export async function readTree(): Promise<VaultTree> {
  const infos = await spaceInfos()
  const reachable = spaces.filter((s) => s.available)
  const perSpace = await Promise.all(reachable.map(readSpaceNotebooks))
  return { spaces: infos, notebooks: perSpace.flat() }
}

/** Legt ein Notizbuch im gewählten Speicherort an. */
export async function createNotebook(name: string, spaceId: string): Promise<string> {
  const { space } = locate(spaceId)
  const dir = await uniquePath(space.path, sanitizeName(name), '')
  await fs.mkdir(dir, { recursive: true })
  await writeAtomic(
    join(dir, '.notebook.json'),
    JSON.stringify({ v: SCHEMA_VERSION, sectionOrder: [] }, null, 2)
  )
  return rel(dir)
}

export async function createSection(notebookPath: string, name: string): Promise<string> {
  const dir = await uniquePath(abs(notebookPath), sanitizeName(name), '')
  await fs.mkdir(dir, { recursive: true })
  await writeAtomic(
    join(dir, '.section.json'),
    JSON.stringify({ v: SCHEMA_VERSION, pageOrder: [] }, null, 2)
  )
  return rel(dir)
}

export async function createPage(sectionPath: string, title: string): Promise<string> {
  const dir = abs(sectionPath)
  const file = await uniquePath(dir, sanitizeName(title), PAGE_SUFFIX)
  const now = new Date().toISOString()
  const page: Page = {
    v: SCHEMA_VERSION,
    id: ulid(),
    title: basename(file).slice(0, -PAGE_SUFFIX.length),
    created: now,
    modified: now,
    background: 'lines',
    elements: [],
    strokes: []
  }
  await writeAtomic(file, JSON.stringify(page))
  return rel(file)
}

export async function readPage(
  relFile: string,
  opts: { strokes?: boolean } = {}
): Promise<LoadedPage> {
  const path = abs(relFile)
  await ensureLocal(path)
  const [raw, stat] = await Promise.all([fs.readFile(path, 'utf8'), fs.stat(path)])
  const page = JSON.parse(raw) as Page
  page.title = basename(path).slice(0, -PAGE_SUFFIX.length)
  if (!Array.isArray(page.strokes)) page.strokes = []
  if (!Array.isArray(page.elements)) page.elements = []
  // Striche aus den Häppchen dazuholen (siehe inkstore.ts). Wer sie nicht braucht (Tag-Übersicht),
  // spart sich das Lesen.
  if (page.id && opts.strokes !== false) page.strokes = await readStrokes(path, page.id, page.strokes)
  return { page, file: relFile, mtimeMs: stat.mtimeMs }
}

/** Die Seitendatei ohne die Striche, in fester Schlüssel-Reihenfolge (ID vorne, siehe peekPageId). */
function pageJson(page: Omit<Page, 'strokes'>, title: string): string {
  const { v: _v, id, title: _t, created, modified: _m, background, elements, ...rest } = page as Page
  void _v
  void _t
  void _m
  delete (rest as Partial<Page>).strokes
  return JSON.stringify({
    v: SCHEMA_VERSION,
    id,
    title,
    created,
    modified: new Date().toISOString(),
    background,
    ...rest,
    elements,
    strokes: []
  })
}

/**
 * Wurde die Seitendatei seit dem Laden fremd verändert (anderes Gerät über Nextcloud), wird die
 * fremde Fassung vorher als Konfliktkopie gesichert — nie überschrieben. Die Kopie bekommt eine
 * eigene ID: sonst teilte sie sich die Strich-Häppchen mit dem Original, und wer die Kopie löscht,
 * nähme die Tinte des Originals mit. Die Striche beider Fassungen bleiben ohnehin im Original
 * vereint (jedes Gerät schreibt eigene Häppchen).
 */
async function saveConflictCopy(path: string, expectedMtimeMs: number | null): Promise<string | undefined> {
  if (expectedMtimeMs == null) return undefined
  const stat = await fs.stat(path).catch(() => null)
  if (!stat || Math.abs(stat.mtimeMs - expectedMtimeMs) <= 1) return undefined
  const stamp = new Date().toISOString().replace(/[:.]/g, '-').slice(0, 19)
  const title = basename(path).slice(0, -PAGE_SUFFIX.length)
  const target = await uniquePath(dirname(path), `${title} (Konflikt ${stamp})`, PAGE_SUFFIX)
  const theirs = await readJson<Page>(path)
  if (theirs) {
    theirs.id = ulid()
    await writeAtomic(target, JSON.stringify(theirs))
  } else {
    await fs.copyFile(path, target)
  }
  return rel(target)
}

/** Striche, die (noch) in der Seitendatei auf der Platte stehen — für alte Seiten. */
async function inlineStrokes(path: string): Promise<Stroke[]> {
  const onDisk = await readJson<Page>(path)
  return Array.isArray(onDisk?.strokes) ? onDisk.strokes : []
}

/**
 * Speichert nur, was sich geändert hat: die (kleine) Seitendatei und die betroffenen
 * Strich-Häppchen. `onWritten` meldet jede geschriebene Datei — der Dateiwächter soll eigene
 * Schreibvorgänge nicht für Änderungen von aussen halten.
 */
export async function writePageDelta(
  relFile: string,
  delta: PageDelta,
  expectedMtimeMs: number | null,
  onWritten?: (absPath: string) => void
): Promise<SaveResult> {
  const path = abs(relFile)
  const conflictFile = await saveConflictCopy(path, expectedMtimeMs)
  const page = { ...delta.page }
  if (!page.id) page.id = ulid()

  // Immer durch writeStrokes, auch ohne geänderte Striche: bei einer alten Seite ziehen dabei die
  // Striche aus der Seitendatei in die Häppchen um. Erst danach darf die Seitendatei mit
  // `strokes: []` geschrieben werden, sonst wäre die Tinte weg. Ohne Arbeit schreibt es nichts.
  const written = await writeStrokes(path, page.id, delta.upserts, delta.removes, () => inlineStrokes(path))
  for (const f of written) onWritten?.(f)

  onWritten?.(path)
  await writeAtomic(path, pageJson(page, basename(path).slice(0, -PAGE_SUFFIX.length)))
  const stat = await fs.stat(path)
  return { mtimeMs: stat.mtimeMs, conflictFile, id: page.id }
}

/**
 * Speichert eine vollständige Seite (Assistent, ältere Aufrufer). Der Unterschied zu den Häppchen
 * wird hier ermittelt, geschrieben wird wie bei writePageDelta nur das Geänderte.
 */
export async function writePage(
  relFile: string,
  page: Page,
  expectedMtimeMs: number | null,
  onWritten?: (absPath: string) => void
): Promise<SaveResult> {
  const path = abs(relFile)
  const id = page.id || ulid()
  const { upserts, removes } = await diffStrokes(path, id, await inlineStrokes(path), page.strokes ?? [])
  const { strokes: _s, ...rest } = page
  void _s
  return writePageDelta(relFile, { page: { ...rest, id }, upserts, removes }, expectedMtimeMs, onWritten)
}

/** Häppchen einer Seite mitnehmen, wenn sie in einen anderen Ordner zieht. */
async function carryStrokes(fromPage: string, toPage: string): Promise<void> {
  const id = await peekPageId(toPage)
  if (!id) return
  // Liegt im alten Ordner noch eine Seite mit derselben ID (z. B. eine Nextcloud-Konfliktkopie),
  // braucht sie die Häppchen weiter: dann kopieren statt verschieben.
  const dir = dirname(fromPage)
  let share = false
  for (const name of await fs.readdir(dir).catch(() => [] as string[])) {
    if (!name.endsWith(PAGE_SUFFIX) || join(dir, name) === fromPage) continue
    if ((await peekPageId(join(dir, name))) === id) {
      share = true
      break
    }
  }
  await moveStrokes(fromPage, toPage, id, share).catch(() => undefined)
  forgetInk(fromPage, id)
}

/* ---------- Handschrift-Transkription (Sidecar) ---------- */

/**
 * `<Seite>.page.json` → `<Seite>.ink.json`. Der Cache liegt bewusst neben der Seite statt in ihr:
 * er synchronisiert dann über Nextcloud mit (kein Gerät transkribiert zweimal dasselbe), und die
 * Seitendatei bleibt frei von abgeleiteten Daten — ein Transkriptionslauf macht sie nicht dirty.
 */
function inkPath(relFile: string): string {
  return `${abs(relFile).slice(0, -PAGE_SUFFIX.length)}${INK_SUFFIX}`
}

export async function readInk(relFile: string): Promise<InkCache> {
  return (await readJson<InkCache>(inkPath(relFile))) ?? { v: SCHEMA_VERSION, blocks: [] }
}

export async function writeInk(relFile: string, cache: InkCache): Promise<void> {
  await writeAtomic(inkPath(relFile), JSON.stringify({ ...cache, v: SCHEMA_VERSION }))
}

/** Verschiebt/entfernt den Sidecar mit, wenn die Seite umzieht. Fehlt er, passiert nichts. */
async function moveInkBeside(fromPage: string, toPage: string | null): Promise<void> {
  const from = `${fromPage.slice(0, -PAGE_SUFFIX.length)}${INK_SUFFIX}`
  if (!(await exists(from))) return
  if (!toPage) {
    await fs.rm(from, { force: true })
    return
  }
  await moveFile(from, `${toPage.slice(0, -PAGE_SUFFIX.length)}${INK_SUFFIX}`).catch(() => undefined)
}

/**
 * rename() scheitert über Dateisystemgrenzen hinweg (lokaler Ordner ↔ Nextcloud-Mount, EXDEV).
 * Dann bleibt nur kopieren und das Original entfernen.
 */
async function moveFile(from: string, to: string): Promise<void> {
  try {
    await fs.rename(from, to)
  } catch (err) {
    if ((err as NodeJS.ErrnoException).code !== 'EXDEV') throw err
    await fs.copyFile(from, to)
    await fs.rm(from)
  }
}

export async function renameEntry(relPath: string, newName: string): Promise<string> {
  const from = abs(relPath)
  const isPage = from.endsWith(PAGE_SUFFIX)
  const target = await uniquePath(dirname(from), sanitizeName(newName), isPage ? PAGE_SUFFIX : '')
  await fs.rename(from, target)
  if (isPage) await moveInkBeside(from, target)
  if (isPage) {
    const loaded = await readJson<Page>(target)
    if (loaded) {
      loaded.title = basename(target).slice(0, -PAGE_SUFFIX.length)
      await writeAtomic(target, JSON.stringify(loaded))
    }
  }
  return rel(target)
}

/**
 * Verschiebt eine Seite in einen anderen Abschnitt — auch über Notizbücher hinweg, die Ordner-
 * struktur kennt dabei keinen Unterschied. Anlagen liegen abschnittsgebunden unter assets/, also
 * müssen alle vom Seiteninhalt referenzierten Dateien mit umziehen; der Inhalts-Hash im Namen
 * sorgt dafür, dass ein im Ziel schon vorhandenes Duplikat übersprungen wird.
 */
export async function movePage(relFile: string, targetSectionPath: string): Promise<string> {
  const from = abs(relFile)
  const targetDir = abs(targetSectionPath)
  const sourceDir = dirname(from)
  if (sourceDir === targetDir) return relFile

  const page = await readJson<Page>(from)
  if (page) {
    const assetNames = new Set(
      page.elements.flatMap((el) => ('asset' in el && typeof el.asset === 'string' ? [el.asset] : []))
    )
    if (assetNames.size) {
      const sourceAssets = join(sourceDir, 'assets')
      const targetAssets = join(targetDir, 'assets')
      await fs.mkdir(targetAssets, { recursive: true })
      for (const name of assetNames) {
        const src = join(sourceAssets, name)
        const dest = join(targetAssets, name)
        if (!(await exists(dest)) && (await exists(src))) await fs.copyFile(src, dest)
      }
    }
  }

  const target = await uniquePath(targetDir, basename(from).slice(0, -PAGE_SUFFIX.length), PAGE_SUFFIX)
  await moveFile(from, target)
  await moveInkBeside(from, target)
  await carryStrokes(from, target)
  return rel(target)
}

/** Wirft, wenn im Ordner noch nicht heruntergeladene Nextcloud-Platzhalter liegen. */
export async function assertNoPlaceholders(dir: string): Promise<void> {
  for (const entry of await fs.readdir(dir, { withFileTypes: true })) {
    if (entry.isDirectory()) {
      if (entry.name !== TRASH_DIR) await assertNoPlaceholders(join(dir, entry.name))
    } else if (entry.name.endsWith(PLACEHOLDER_SUFFIX)) {
      throw new Error(
        'Das Notizbuch enthält noch nicht heruntergeladene Nextcloud-Dateien. Bitte warten, bis alles synchronisiert ist, und es dann erneut versuchen.'
      )
    }
  }
}

/**
 * Verschiebt ein ganzes Notizbuch in einen anderen Speicherort. Zwischen zwei Mounts (lokal ↔
 * Nextcloud) scheitert rename(); dann wird kopiert und erst nach vollständigem Kopieren das
 * Original entfernt — ein Abbruch mittendrin hinterlässt das Original unberührt.
 */
export async function moveNotebook(relPath: string, targetSpaceId: string): Promise<string> {
  if (relPath.split('/').length !== 2) throw new Error('Auf diese Weise lassen sich nur ganze Notizbücher verschieben.')
  const from = abs(relPath)
  const { space: source } = locate(relPath)
  const { space: target } = locate(targetSpaceId)
  if (source.id === target.id) return relPath

  await assertNoPlaceholders(from)
  const dest = await uniquePath(target.path, basename(from), '')
  try {
    await fs.rename(from, dest)
  } catch (err) {
    if ((err as NodeJS.ErrnoException).code === 'ENOENT') throw err
    try {
      await fs.cp(from, dest, { recursive: true, errorOnExist: true, force: false })
    } catch (copyErr) {
      await fs.rm(dest, { recursive: true, force: true }).catch(() => undefined)
      throw copyErr
    }
    await fs.rm(from, { recursive: true })
  }
  return rel(dest)
}

/** Löschen heißt hier: in <Vault>/.trash verschieben. Notizen sollen nie einfach weg sein. */
/** Liefert den Ort im Papierkorb zurück — damit sich das Wegwerfen rückgängig machen lässt. */
export async function trashEntry(relPath: string): Promise<string> {
  const from = abs(relPath)
  const { space } = locate(relPath)
  const stamp = new Date().toISOString().replace(/[:.]/g, '-').slice(0, 19)
  // Der Papierkorb liegt im Speicherort der Sache — ein Löschen darf nie über die Grenze wandern.
  const trashDir = join(space.path, TRASH_DIR, stamp)
  await fs.mkdir(trashDir, { recursive: true })
  const target = join(trashDir, basename(from))
  await fs.rename(from, target)
  if (from.endsWith(PAGE_SUFFIX)) {
    await moveInkBeside(from, target)
    await carryStrokes(from, target)
  }
  return rel(target)
}

/**
 * Holt etwas aus dem Papierkorb an seinen alten Platz zurück. Ist dort inzwischen etwas anderes
 * entstanden, bekommt die Rückkehr einen freien Namen statt das Neue zu überschreiben.
 */
export async function restoreEntry(trashRel: string, originalRel: string): Promise<string> {
  const from = abs(trashRel)
  const wanted = abs(originalRel)
  const isPage = wanted.endsWith(PAGE_SUFFIX)
  const base = isPage ? basename(wanted).slice(0, -PAGE_SUFFIX.length) : basename(wanted)
  await fs.mkdir(dirname(wanted), { recursive: true })
  const target = await uniquePath(dirname(wanted), base, isPage ? PAGE_SUFFIX : '')
  await fs.rename(from, target)
  if (isPage) {
    await moveInkBeside(from, target)
    await carryStrokes(from, target)
  }
  return rel(target)
}

/**
 * Assets liegen inhaltsadressiert neben dem Abschnitt. Gleicher Inhalt ergibt denselben Namen:
 * doppelt eingefügte Folien belegen den Platz nur einmal und können über Nextcloud nie
 * konfliktieren, weil eine Datei mit diesem Namen immer dieselben Bytes enthält.
 */
export async function importAsset(
  sectionPath: string,
  bytes: Uint8Array,
  ext: string
): Promise<string> {
  const dir = join(abs(sectionPath), 'assets')
  await fs.mkdir(dir, { recursive: true })
  const safeExt = ext.replace(/[^a-z0-9]/gi, '').slice(0, 8).toLowerCase() || 'bin'
  const name = `${createHash('sha256').update(bytes).digest('hex').slice(0, 32)}.${safeExt}`
  const target = join(dir, name)
  if (!(await exists(target))) await fs.writeFile(target, bytes)
  return name
}

/**
 * Absoluter Pfad einer Anlage. basename() schneidet alles Pfadartige aus dem Asset-Namen weg,
 * abs() prüft zusätzlich, dass das Ergebnis im Vault bleibt — der Name kommt aus einer
 * Seiten-Datei und darf deshalb nicht als vertrauenswürdig gelten.
 */
export function assetFile(sectionPath: string, asset: string): string {
  return join(abs(sectionPath), 'assets', basename(asset))
}

/** Liest eine Anlage roh ein — z.B. eine PDF, die pdf.js im Renderer rastern soll. */
export async function readAsset(sectionPath: string, asset: string): Promise<Buffer> {
  const file = assetFile(sectionPath, asset)
  await ensureLocal(file)
  return fs.readFile(file)
}

/** Grösse einer Anlage in Bytes — pdf.js braucht sie, bevor es Stücke anfordert. */
export async function assetSize(sectionPath: string, asset: string): Promise<number> {
  const file = assetFile(sectionPath, asset)
  await ensureLocal(file)
  return (await fs.stat(file)).size
}

/**
 * Liest nur den Bereich [start, end) einer Anlage. Damit muss eine 150-MB-PDF nicht am Stück durch
 * die IPC — das Kopieren hat die Oberfläche beim Öffnen spürbar einfrieren lassen.
 */
export async function readAssetRange(
  sectionPath: string,
  asset: string,
  start: number,
  end: number
): Promise<Buffer> {
  const handle = await fs.open(assetFile(sectionPath, asset), 'r')
  try {
    const length = Math.max(0, end - start)
    const buffer = Buffer.alloc(length)
    const { bytesRead } = await handle.read(buffer, 0, length, start)
    return buffer.subarray(0, bytesRead)
  } finally {
    await handle.close()
  }
}

/** Setzt oder löscht die Farbe eines Notizbuchs/Abschnitts — dieselbe Metadatei wie setOrder. */
export async function setColor(relPath: string, color: string | null): Promise<void> {
  const dir = abs(relPath)
  const metaFile = (await exists(join(dir, '.section.json')))
    ? join(dir, '.section.json')
    : join(dir, '.notebook.json')

  const meta = (await readJson<Record<string, unknown>>(metaFile)) ?? { v: SCHEMA_VERSION }
  if (color) meta.color = color
  else delete meta.color
  await writeAtomic(metaFile, JSON.stringify(meta, null, 2))
}

export async function setOrder(containerPath: string, order: string[]): Promise<void> {
  const dir = abs(containerPath)
  // Die Wurzel eines Speicherorts hat nur die Kennung als Pfad, ohne „/“ dahinter.
  const isVaultRoot = !containerPath.includes('/')
  const metaFile = isVaultRoot
    ? join(dir, 'vault.json')
    : (await exists(join(dir, '.section.json')))
      ? join(dir, '.section.json')
      : join(dir, '.notebook.json')

  // Ein Abschnitt kann Seiten *und* Unterabschnitte enthalten; woran die Reihenfolge hängt,
  // verrät die Endung der übergebenen Namen.
  const key = metaFile.endsWith('vault.json')
    ? 'notebookOrder'
    : order.some((name) => name.endsWith(PAGE_SUFFIX))
      ? 'pageOrder'
      : 'sectionOrder'

  const meta = (await readJson<Record<string, unknown>>(metaFile)) ?? { v: SCHEMA_VERSION }
  meta[key] = order
  await writeAtomic(metaFile, JSON.stringify(meta, null, 2))
}
