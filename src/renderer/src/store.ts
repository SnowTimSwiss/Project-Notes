import { cleanError } from './util/errors.js'
import { create } from 'zustand'
import { ulid } from 'ulid'
import { translateBbox, translatePoints } from './canvas/ink.js'
import { filesToElements, type PdfImportMode } from './util/insert.js'
import { bottomEdge } from '@shared/elements.js'
import { beginRecording, type RecordingHandle } from './util/recording.js'
import type {
  AudioElement,
  Page,
  PageElement,
  SaveResult,
  ShapeKind,
  SpaceInfo,
  Stroke,
  TextElement,
  VaultTree
} from '@shared/types.js'
import { SCHEMA_VERSION } from '@shared/types.js'
import type { Viewport } from './canvas/ink.js'
import { applyTheme, rememberTheme, resolveTheme, type Theme } from './theme.js'
import { applyOps, invert, type Op } from '@shared/ops.js'

export type { Op }

export type Tool = 'select' | 'pen' | 'highlighter' | 'eraser' | 'lasso' | 'shape'

/** Menüband-Register wie in Office. 'file' ist kein Register, sondern die Backstage-Ansicht. */
export type RibbonTab = 'start' | 'draw' | 'insert' | 'view'

interface State {
  /** Die Speicherorte, in ihrer Reihenfolge. Leer, solange noch keiner eingerichtet ist. */
  spaces: SpaceInfo[]
  tree: VaultTree | null

  currentFile: string | null
  page: Page | null
  mtimeMs: number | null
  dirty: boolean
  rev: number
  notice: string | null
  /** Kennung der aktuellen Meldung, falls sie sich dauerhaft abschalten lässt. */
  noticeKey: string | null

  /** Welches Notizbuch/welcher Abschnitt gerade in der Navigation aufgeklappt ist —
   *  unabhängig davon, ob überhaupt eine Seite offen ist. */
  activeNotebook: string | null
  activeSection: string | null
  /** Eben erst angelegte Seite — die Seitenliste öffnet dafür einmalig das Namensfeld, genau wie
   *  bei einem neuen Abschnitt. Egal ob die Erstellung von dort oder aus dem Kontextmenü kam. */
  justCreatedPage: string | null

  tool: Tool
  ribbonTab: RibbonTab
  /** Vollflächige Datei-Ansicht (Office-„Backstage“) statt eines Dropdown-Popups. */
  backstage: boolean
  /** Eingeklapptes Menüband (Strg+F1) — nur die Registerleiste bleibt stehen. */
  ribbonCollapsed: boolean
  /** Offene Auswahl für „Verknüpfung einfügen“; true, wenn ein getipptes @ sie ausgelöst hat. */
  linkPicker: { fromAt: boolean } | null
  /** Übersicht „Aufgaben und Tags“ offen? */
  tagsOpen: boolean
  theme: Theme
  /** Wartet auf die Wahl "Ausdruck / Ausdruck + Datei / nur Datei" — gesetzt, sobald unter den
   *  eingefügten Dateien ein PDF ist; die eigentliche Verarbeitung folgt erst nach der Wahl. */
  importPrompt: { files: File[]; sectionPath: string; x: number; y: number; z: number } | null
  penColor: string
  penSize: number
  highlighterColor: string
  /** Welche Form das Form-Werkzeug gerade aufzieht, und in welchem Stil. */
  shapeKind: ShapeKind
  shapeStroke: string
  shapeFill: string | null
  shapeWidth: number
  selection: string[]
  /** Per Lasso ausgewählte Striche — parallel zu selection (Elemente). */
  selectedStrokes: string[]
  editingId: string | null
  viewport: Viewport

  undoStack: Op[][]
  redoStack: Op[][]

  /** Läuft gerade eine Tonaufnahme — welche Seite sie startete, und seit wann. Bleibt gesetzt,
   *  auch wenn man inzwischen auf eine andere Seite navigiert (siehe util/recording.ts). */
  recording: { file: string; sectionPath: string; pageTitle: string; startedAt: number } | null

  init(): Promise<void>
  /** Fügt einen Ordner als Speicherort hinzu — die Notizbücher erscheinen danach in der Liste. */
  addSpace(): Promise<void>
  renameSpace(id: string, name: string): Promise<void>
  /** Nimmt den Speicherort nur aus der Liste; die Dateien bleiben liegen. */
  removeSpace(id: string): Promise<void>
  refreshTree(): Promise<void>
  openPage(file: string): Promise<void>
  /** Verschiebt eine Seite in einen anderen Abschnitt (per Drag&Drop aus der Seitenliste) — bleibt
   *  sie gerade geöffnet, wird sie unter dem neuen Pfad nahtlos weitergeführt. */
  movePage(file: string, targetSectionPath: string): Promise<void>
  /** Verschiebt ein Notizbuch in einen anderen Speicherort (Drag&Drop); offene Seite zieht mit um. */
  moveNotebook(path: string, spaceId: string): Promise<void>
  reloadPage(): Promise<void>
  save(): Promise<void>

  commit(ops: Op[]): void
  /** Änderung ohne Undo-Eintrag — für laufendes Ziehen/Skalieren. */
  patchEl(id: string, patch: Partial<PageElement>): void
  /** Wie patchEl, aber für mehrere Elemente auf einmal — gemeinsames Ziehen einer Mehrfachauswahl. */
  patchMany(patches: { id: string; patch: Partial<PageElement> }[]): void
  /** Wie patchMany, für Striche — gemeinsames Ziehen einer Lasso-Auswahl. */
  patchStrokes(patches: { id: string; after: Partial<Stroke> }[]): void
  /** Wendet Ops ohne Undo-Eintrag an; die Geste committet am Ende einmal gesammelt. */
  applySilently(ops: Op[]): void
  undo(): void
  redo(): void

  addTextAt(x: number, y: number): string
  addElements(elements: PageElement[]): void
  removeSelected(): void
  /** Wählt alle Elemente und Striche der offenen Seite aus (Strg+A ausserhalb von Text). */
  selectAll(): void
  /** Auswahl (Elemente und Striche) versetzt kopieren — die Kopie ist danach ausgewählt. */
  duplicateSelected(): void
  /** Ebenen der ausgewählten Elemente ganz nach vorn bzw. ganz nach hinten schieben. */
  raiseSelected(toFront: boolean): void
  /** Abschnittsordner der offenen Seite — dort liegen die Assets. */
  sectionPath(): string | null
  topZ(): number

  setTool(tool: Tool): void
  setRibbonTab(tab: RibbonTab): void
  setBackstage(open: boolean): void
  setRibbonCollapsed(collapsed: boolean): void
  setTheme(theme: Theme): void
  toggleTheme(): void
  setTagsOpen(open: boolean): void
  setTagsOpen(open: boolean): void
  setLinkPicker(state: { fromAt: boolean } | null): void
  /** Startet die PDF-Nachfrage; files() enthält alle eingefügten Dateien, nicht nur die PDFs. */
  promptImport(files: File[], sectionPath: string, at: { x: number; y: number }, z: number): void
  cancelImport(): void
  resolveImport(mode: PdfImportMode): Promise<void>
  setPen(patch: { color?: string; size?: number }): void
  setHighlighterColor(color: string): void
  setShapeStyle(patch: { kind?: ShapeKind; stroke?: string; fill?: string | null; width?: number }): void
  setSelection(ids: string[]): void
  setSelectedStrokes(ids: string[]): void
  setEditing(id: string | null): void
  setViewport(next: Viewport): void
  /** `key` macht die Meldung abschaltbar („nicht mehr anzeigen"). */
  setNotice(text: string | null, key?: string): void
  /** Blendet diese Art Meldung künftig aus; gemerkt im Browserspeicher dieses Rechners. */
  muteNotice(key: string): void
  setBackground(background: Page['background']): void
  setActiveNotebook(path: string | null): void
  setActiveSection(path: string | null): void
  setJustCreatedPage(file: string | null): void

  /** Startet die Mikrofonaufnahme auf der gerade offenen Seite. */
  startRecording(): Promise<void>
  /** Stoppt sie und hängt das Ergebnis an die Seite an, auf der sie gestartet wurde — auch wenn
   *  inzwischen eine andere Seite offen ist. */
  stopRecording(): Promise<void>
}

let saveTimer: ReturnType<typeof setTimeout> | null = null

/**
 * Die Striche der offenen Seite, wie sie zuletzt auf der Platte standen. Beim Speichern wird nur
 * der Unterschied dazu geschickt (per Objektidentität, die Striche werden nie verändert, nur
 * ersetzt). Bei einer vollgeschriebenen Seite muss das Fenster so nicht mehr jedes Mal alle
 * Striche kopieren und umwandeln.
 */
let savedInk: { id: string; strokes: Stroke[] } | null = null

function rememberSaved(page: Page | null): void {
  savedInk = page?.id ? { id: page.id, strokes: page.strokes } : null
}

function strokeDelta(prev: Stroke[], next: Stroke[]): { upserts: Stroke[]; removes: string[] } {
  const before = new Set(prev)
  const after = new Set(next)
  const upserts = next.filter((s) => !before.has(s))
  const changed = new Set(upserts.map((s) => s.id))
  const removes = prev.filter((s) => !after.has(s) && !changed.has(s.id)).map((s) => s.id)
  return { upserts, removes }
}
/** Die eigentliche Aufnahme lebt ausserhalb des reaktiven States (wie saveTimer) — nur ihr
 *  Vorhandensein und ihre Startzeit müssen die UI erreichen, das Handle selbst nicht. */
let activeRecording: { handle: RecordingHandle; file: string; sectionPath: string } | null = null

const MUTED_NOTICES = 'ui-muted-notices'

/** Welche Meldungsarten der Benutzer dauerhaft weggeklickt hat. */
function mutedNotices(): string[] {
  try {
    const raw = localStorage.getItem(MUTED_NOTICES)
    return raw ? (JSON.parse(raw) as string[]) : []
  } catch {
    return []
  }
}

const UI_PREFS = 'ui-prefs'
const UI_LAST = 'ui-last-open'

interface Prefs {
  penColor: string
  penSize: number
  highlighterColor: string
  shapeKind: ShapeKind
  shapeStroke: string
  shapeFill: string | null
  shapeWidth: number
  ribbonTab: RibbonTab
}

interface LastOpen {
  file: string | null
  notebook: string | null
  section: string | null
}

function readJson<T>(key: string): Partial<T> {
  try {
    const raw = localStorage.getItem(key)
    const parsed: unknown = raw ? JSON.parse(raw) : null
    return parsed && typeof parsed === 'object' ? (parsed as Partial<T>) : {}
  } catch {
    return {}
  }
}

function writeJson(key: string, value: unknown): void {
  try {
    localStorage.setItem(key, JSON.stringify(value))
  } catch {
    // Privater Modus o. ä. — dann startet die App eben beim nächsten Mal mit den Vorgaben.
  }
}

const str = (v: unknown, fallback: string): string => (typeof v === 'string' && v ? v : fallback)
const num = (v: unknown, min: number, max: number, fallback: number): number =>
  typeof v === 'number' && Number.isFinite(v) ? Math.min(max, Math.max(min, v)) : fallback

const RIBBON_TABS: RibbonTab[] = ['start', 'draw', 'insert', 'view']
const SHAPE_KINDS: ShapeKind[] = ['rect', 'rounded', 'ellipse', 'triangle', 'diamond', 'line', 'arrow']

/** Stiftbreite, Farben und Form-Stil überleben einen Neustart — wie in OneNote bleibt der Stift so,
 *  wie man ihn zuletzt eingestellt hat. */
function loadPrefs(): Prefs {
  const raw = readJson<Prefs>(UI_PREFS)
  const tab = RIBBON_TABS.find((t) => t === raw.ribbonTab)
  const kind = SHAPE_KINDS.find((k) => k === raw.shapeKind)
  return {
    penColor: str(raw.penColor, '#1b1d22'),
    penSize: num(raw.penSize, 1, 12, 3.2),
    highlighterColor: str(raw.highlighterColor, '#ffe066'),
    shapeKind: kind ?? 'rect',
    shapeStroke: str(raw.shapeStroke, '#1b1d22'),
    shapeFill: raw.shapeFill === null || typeof raw.shapeFill === 'string' ? raw.shapeFill : null,
    shapeWidth: num(raw.shapeWidth, 0.5, 40, 2),
    ribbonTab: tab ?? 'start'
  }
}

function savePrefs(s: Prefs): void {
  writeJson(UI_PREFS, {
    penColor: s.penColor,
    penSize: s.penSize,
    highlighterColor: s.highlighterColor,
    shapeKind: s.shapeKind,
    shapeStroke: s.shapeStroke,
    shapeFill: s.shapeFill,
    shapeWidth: s.shapeWidth,
    ribbonTab: s.ribbonTab
  })
}

function loadLast(): LastOpen {
  const raw = readJson<LastOpen>(UI_LAST)
  const text = (v: unknown): string | null => (typeof v === 'string' && v ? v : null)
  return { file: text(raw.file), notebook: text(raw.notebook), section: text(raw.section) }
}

function rememberLast(patch: Partial<LastOpen>): void {
  Object.assign(last, patch)
  writeJson(UI_LAST, last)
}

/**
 * Zoom und Ausschnitt je Seite, nur auf diesem Gerät (Browserspeicher): ein Tablet und ein
 * Desktop zoomen verschieden, und die synchronisierte Seitendatei bleibt frei von Anzeigezustand.
 * Die zuletzt benutzten Seiten bleiben erhalten, ältere fallen heraus.
 */
const UI_VIEWPORTS = 'ui-viewports'
const MAX_VIEWPORTS = 300
const DEFAULT_VIEWPORT: Viewport = { tx: 0, ty: 0, zoom: 1 }
const savedViewports = new Map<string, Viewport>(
  Object.entries(readJson<Record<string, Viewport>>(UI_VIEWPORTS)).filter(
    (entry): entry is [string, Viewport] => {
      const v = entry[1]
      return !!v && Number.isFinite(v.tx) && Number.isFinite(v.ty) && Number.isFinite(v.zoom) && v.zoom > 0
    }
  )
)
let viewportTimer: ReturnType<typeof setTimeout> | null = null

function rememberViewport(file: string, v: Viewport): void {
  savedViewports.delete(file) // ans Ende = zuletzt benutzt
  savedViewports.set(file, { tx: v.tx, ty: v.ty, zoom: v.zoom })
  while (savedViewports.size > MAX_VIEWPORTS) savedViewports.delete(savedViewports.keys().next().value!)
  if (viewportTimer) clearTimeout(viewportTimer)
  viewportTimer = setTimeout(() => writeJson(UI_VIEWPORTS, Object.fromEntries(savedViewports)), 500)
}

/** Zählt jeden openPage()-Aufruf durch, damit eine spät zurückkommende (z. B. über einen
 *  langsamen Netzwerk-Mount) Antwort auf einen älteren Klick nicht die Navigation eines
 *  inzwischen ausgelösten neueren Klicks überschreibt. */
let openSeq = 0
/** Dasselbe Prinzip für refreshTree() — siehe dort. */
let treeSeq = 0

const prefs = loadPrefs()
const last = loadLast()

export const useStore = create<State>((set, get) => ({
  spaces: [],
  tree: null,
  currentFile: null,
  page: null,
  mtimeMs: null,
  dirty: false,
  rev: 0,
  notice: null,
  noticeKey: null,

  activeNotebook: last.notebook,
  activeSection: last.section,
  justCreatedPage: null,

  tool: 'select',
  ribbonTab: prefs.ribbonTab,
  backstage: false,
  ribbonCollapsed: localStorage.getItem('ui-ribbon-collapsed') === '1',
  linkPicker: null,
  tagsOpen: false,
  theme: resolveTheme(),
  importPrompt: null,
  penColor: prefs.penColor,
  penSize: prefs.penSize,
  highlighterColor: prefs.highlighterColor,
  shapeKind: prefs.shapeKind,
  shapeStroke: prefs.shapeStroke,
  shapeFill: prefs.shapeFill,
  shapeWidth: prefs.shapeWidth,
  selection: [],
  selectedStrokes: [],
  editingId: null,
  viewport: { tx: 0, ty: 0, zoom: 1 },

  undoStack: [],
  redoStack: [],

  recording: null,

  async init() {
    await get().refreshTree()
    // Die zuletzt offene Seite wieder aufschlagen. Gibt es sie nicht mehr (gelöscht, Speicherort
    // entfernt), bleibt es beim leeren Start — activeNotebook/-Section korrigiert die Navigation.
    const file = last.file
    if (!file || get().currentFile) return
    try {
      await get().openPage(file)
    } catch {
      rememberLast({ file: null })
    }
  },

  async addSpace() {
    const added = await window.notes.addSpace()
    if (!added) return
    await get().refreshTree()
  },

  async renameSpace(id, name) {
    await window.notes.renameSpace(id, name)
    await get().refreshTree()
  },

  async removeSpace(id) {
    const state = get()
    const belongs = (file: string | null): boolean => !!file && file.startsWith(`${id}/`)
    // Eine laufende Aufnahme schreibt beim Stoppen in ihren Speicherort — dann lieber nichts tun.
    if (state.recording && belongs(state.recording.file)) {
      state.setNotice('Hier läuft gerade eine Aufnahme. Stopp sie zuerst, dann kannst du den Speicherort entfernen.')
      return
    }
    if (state.dirty && belongs(state.currentFile)) await state.save()
    await window.notes.removeSpace(id)
    if (belongs(state.currentFile)) {
      set({ currentFile: null, page: null, mtimeMs: null, dirty: false, undoStack: [], redoStack: [] })
    }
    if (belongs(state.activeNotebook)) set({ activeNotebook: null, activeSection: null })
    await get().refreshTree()
  },

  async refreshTree() {
    const seq = ++treeSeq
    const tree = await window.notes.readTree()
    // Mehrere Aufrufe können sich überlappen (Aktion löst sofort einen Refresh aus, der
    // Datei-Watcher schickt kurz danach noch einen) — eine spät zurückkommende Antwort darf
    // eine inzwischen frischere nie überschreiben, sonst flackert der Baum auf einen alten Stand.
    if (seq !== treeSeq) return
    set({ tree, spaces: tree.spaces })
  },

  async openPage(file) {
    const seq = ++openSeq
    if (get().dirty) await get().save()
    const loaded = await window.notes.readPage(file)
    // Ein inzwischen ausgelöster neuerer Klick hat längst eine eigene openPage() gestartet —
    // dann gehört diese späte Antwort weggeworfen statt die Navigation zurückzuspringen.
    if (seq !== openSeq) return
    // Pfad ist immer <Speicherort>/<Notizbuch>/<Abschnitt>[/<Unterabschnitt> …]/<Seite>.page.json —
    // beliebig tief verschachtelt (siehe MAX_SECTION_DEPTH). Speicherort und Notizbuch sind deshalb
    // immer die ersten zwei Segmente, der Abschnitt der unmittelbare Elternordner — NIE
    // "drittletztes"/"zweitletztes" Segment, sonst landet activeNotebook bei einer
    // Unterabschnitts-Seite auf einem Pfad, den es gar nicht gibt, und die Navigation springt
    // auf das erste Notizbuch zurück.
    const parts = loaded.file.split('/')
    rememberSaved(loaded.page)
    set({
      currentFile: loaded.file,
      page: loaded.page,
      mtimeMs: loaded.mtimeMs,
      dirty: false,
      undoStack: [],
      redoStack: [],
      selection: [],
      selectedStrokes: [],
      editingId: null,
      viewport: savedViewports.get(loaded.file) ?? { ...DEFAULT_VIEWPORT },
      activeNotebook: parts.slice(0, 2).join('/') || null,
      activeSection: parts.slice(0, -1).join('/') || null
    })
    if ((loaded.page.v ?? 1) > SCHEMA_VERSION) {
      get().setNotice(
        'Diese Seite wurde mit einer neueren Version von Project Notes gespeichert. Bitte aktualisiere die App, damit nichts verloren geht.'
      )
    }
    rememberLast({
      file: loaded.file,
      notebook: parts.slice(0, 2).join('/') || null,
      section: parts.slice(0, -1).join('/') || null
    })
  },

  async movePage(file, targetSectionPath) {
    const next = await window.notes.movePage(file, targetSectionPath)
    await get().refreshTree()
    if (get().currentFile === file) await get().openPage(next)
  },

  async moveNotebook(path, spaceId) {
    const state = get()
    const inside = (file: string | null): boolean => !!file && file.startsWith(`${path}/`)
    if (state.recording && inside(state.recording.file)) {
      state.setNotice('In diesem Notizbuch läuft gerade eine Aufnahme. Stopp sie bitte zuerst.')
      return
    }
    if (state.dirty && inside(state.currentFile)) await state.save()
    let next: string
    try {
      next = await window.notes.moveNotebook(path, spaceId)
    } catch (err) {
      state.setNotice(`Verschieben fehlgeschlagen: ${cleanError(err)}`)
      return
    }
    if (next === path) return
    const remap = (p: string | null): string | null =>
      p && (p === path || p.startsWith(`${path}/`)) ? next + p.slice(path.length) : p
    const current = get().currentFile
    set({ activeNotebook: remap(get().activeNotebook), activeSection: remap(get().activeSection) })
    await get().refreshTree()
    if (inside(current)) await get().openPage(remap(current)!)
    get().setNotice(`Notizbuch verschoben nach „${get().spaces.find((s) => s.id === spaceId)?.name ?? ''}“.`)
  },

  async reloadPage() {
    const file = get().currentFile
    if (!file) return
    const loaded = await window.notes.readPage(file)
    rememberSaved(loaded.page)
    set({ page: loaded.page, mtimeMs: loaded.mtimeMs, dirty: false, undoStack: [], redoStack: [] })
  },

  async save() {
    const { page, currentFile, mtimeMs, dirty, rev } = get()
    if (!page || !currentFile || !dirty) return
    if (saveTimer) {
      clearTimeout(saveTimer)
      saveTimer = null
    }
    let res: SaveResult
    if (savedInk && page.id && savedInk.id === page.id) {
      const { strokes, ...meta } = page
      res = await window.notes.writePageDelta(
        currentFile,
        { page: meta, ...strokeDelta(savedInk.strokes, strokes) },
        mtimeMs
      )
    } else {
      res = await window.notes.writePage(currentFile, page, mtimeMs)
    }
    rememberSaved(res.id ? { ...page, id: res.id } : page)
    // Eine alte Seite ohne ID hat beim Speichern eine bekommen — die gilt ab jetzt auch hier.
    const live = get().page
    if (res.id && live && !live.id) set({ page: { ...live, id: res.id } })
    // Während des Schreibens kann weitergetippt worden sein — dann bleibt "dirty" stehen.
    set({
      mtimeMs: res.mtimeMs,
      dirty: get().rev !== rev,
      notice: res.conflictFile
        ? `Die andere Fassung wurde als „${res.conflictFile}“ gesichert. Deine Änderungen sind erhalten.`
        : get().notice
    })
  },

  commit(ops) {
    const page = get().page
    if (!page || !ops.length) return
    set({
      page: applyOps(page, ops),
      undoStack: [...get().undoStack, ops].slice(-200),
      redoStack: [],
      dirty: true,
      rev: get().rev + 1
    })
    if (saveTimer) clearTimeout(saveTimer)
    saveTimer = setTimeout(() => void get().save(), 800)
  },

  applySilently(ops) {
    const page = get().page
    if (!page || !ops.length) return
    set({ page: applyOps(page, ops), dirty: true, rev: get().rev + 1 })
    if (saveTimer) clearTimeout(saveTimer)
    saveTimer = setTimeout(() => void get().save(), 800)
  },

  patchEl(id, patch) {
    const page = get().page
    if (!page) return
    set({
      page: applyOps(page, [{ t: 'updEl', id, before: {}, after: patch }]),
      dirty: true,
      rev: get().rev + 1
    })
    if (saveTimer) clearTimeout(saveTimer)
    saveTimer = setTimeout(() => void get().save(), 800)
  },

  patchMany(patches) {
    const page = get().page
    if (!page || !patches.length) return
    set({
      page: applyOps(
        page,
        patches.map((p) => ({ t: 'updEl', id: p.id, before: {}, after: p.patch }) as Op)
      ),
      dirty: true,
      rev: get().rev + 1
    })
    if (saveTimer) clearTimeout(saveTimer)
    saveTimer = setTimeout(() => void get().save(), 800)
  },

  patchStrokes(patches) {
    const page = get().page
    if (!page || !patches.length) return
    set({
      page: applyOps(
        page,
        patches.map((p) => ({ t: 'updStroke', id: p.id, before: {}, after: p.after }) as Op)
      ),
      dirty: true,
      rev: get().rev + 1
    })
    if (saveTimer) clearTimeout(saveTimer)
    saveTimer = setTimeout(() => void get().save(), 800)
  },

  undo() {
    const { page, undoStack } = get()
    const ops = undoStack.at(-1)
    if (!page || !ops) return
    const inverse = [...ops].reverse().map(invert)
    set({
      page: applyOps(page, inverse),
      undoStack: undoStack.slice(0, -1),
      redoStack: [...get().redoStack, ops],
      dirty: true,
      rev: get().rev + 1
    })
    if (saveTimer) clearTimeout(saveTimer)
    saveTimer = setTimeout(() => void get().save(), 800)
  },

  redo() {
    const { page, redoStack } = get()
    const ops = redoStack.at(-1)
    if (!page || !ops) return
    set({
      page: applyOps(page, ops),
      redoStack: redoStack.slice(0, -1),
      undoStack: [...get().undoStack, ops],
      dirty: true,
      rev: get().rev + 1
    })
    if (saveTimer) clearTimeout(saveTimer)
    saveTimer = setTimeout(() => void get().save(), 800)
  },

  addTextAt(x, y) {
    const page = get().page
    const id = ulid()
    if (!page) return id
    const topZ = page.elements.reduce((max, el) => Math.max(max, el.z), 0) + 1
    const el: TextElement = { kind: 'text', id, x, y, w: 380, z: topZ, html: '' }
    get().commit([{ t: 'addEl', el }])
    set({ selection: [id], editingId: id })
    return id
  },

  addElements(elements) {
    if (!elements.length) return
    get().commit(elements.map((el) => ({ t: 'addEl', el }) as Op))
    set({ selection: elements.map((el) => el.id), editingId: null })
  },

  sectionPath() {
    const file = get().currentFile
    return file ? file.split('/').slice(0, -1).join('/') : null
  },

  topZ() {
    return (get().page?.elements ?? []).reduce((max, el) => Math.max(max, el.z), 0) + 1
  },

  removeSelected() {
    const { page, selection, selectedStrokes } = get()
    if (!page || (!selection.length && !selectedStrokes.length)) return
    const els = page.elements.filter((e) => selection.includes(e.id))
    const strokes = page.strokes.filter((s) => selectedStrokes.includes(s.id))
    get().commit([
      ...els.map((el) => ({ t: 'delEl', el }) as Op),
      ...strokes.map((stroke) => ({ t: 'delStroke', stroke }) as Op)
    ])
    set({ selection: [], selectedStrokes: [], editingId: null })
  },
  selectAll() {
    const page = get().page
    if (!page) return
    set({
      selection: page.elements.map((el) => el.id),
      selectedStrokes: page.strokes.map((s) => s.id),
      editingId: null
    })
  },

  duplicateSelected() {
    const { page, selection, selectedStrokes } = get()
    if (!page) return
    const els = page.elements.filter((e) => selection.includes(e.id))
    const strokes = page.strokes.filter((s) => selectedStrokes.includes(s.id))
    if (!els.length && !strokes.length) return

    // Versetzt einfügen, sonst liegt die Kopie unsichtbar exakt auf dem Original.
    const offset = 24
    let z = get().topZ()
    const copies: PageElement[] = els.map((el) => ({ ...el, id: ulid(), x: el.x + offset, y: el.y + offset, z: z++ }))
    const strokeCopies: Stroke[] = strokes.map((s) => ({
      ...s,
      id: ulid(),
      points: translatePoints(s.points, offset, offset),
      bbox: translateBbox(s.bbox, offset, offset)
    }))

    get().commit([
      ...copies.map((el) => ({ t: 'addEl', el }) as Op),
      ...strokeCopies.map((stroke) => ({ t: 'addStroke', stroke }) as Op)
    ])
    set({ selection: copies.map((el) => el.id), selectedStrokes: strokeCopies.map((s) => s.id), editingId: null })
  },

  raiseSelected(toFront) {
    const { page, selection } = get()
    if (!page || !selection.length) return
    const zs = page.elements.map((el) => el.z)
    const base = toFront ? Math.max(0, ...zs) + 1 : Math.min(0, ...zs) - selection.length
    const ops = page.elements
      .filter((el) => selection.includes(el.id))
      .map((el, i) => ({ t: 'updEl', id: el.id, before: { z: el.z }, after: { z: base + i } }) as Op)
    get().commit(ops)
  },

  setTool(tool) {
    set({ tool, editingId: tool === 'select' ? get().editingId : null })
  },
  setRibbonTab(tab) {
    set({ ribbonTab: tab, backstage: false })
    savePrefs(get())
  },
  setBackstage(open) {
    set({ backstage: open })
  },
  setRibbonCollapsed(collapsed) {
    localStorage.setItem('ui-ribbon-collapsed', collapsed ? '1' : '0')
    set({ ribbonCollapsed: collapsed })
  },
  setTheme(theme) {
    applyTheme(theme)
    rememberTheme(theme)
    set({ theme })
  },
  toggleTheme() {
    get().setTheme(get().theme === 'dark' ? 'light' : 'dark')
  },
  setTagsOpen(open) {
    set({ tagsOpen: open })
  },
  setLinkPicker(state) {
    set({ linkPicker: state })
  },
  promptImport(files, sectionPath, at, z) {
    set({ importPrompt: { files, sectionPath, x: at.x, y: at.y, z } })
  },
  cancelImport() {
    set({ importPrompt: null })
  },
  async resolveImport(mode) {
    const prompt = get().importPrompt
    if (!prompt) return
    set({ importPrompt: null })
    const elements = await filesToElements(
      prompt.files,
      prompt.sectionPath,
      { x: prompt.x, y: prompt.y },
      prompt.z,
      mode
    )
    get().addElements(elements)
  },
  setPen(patch) {
    set({
      penColor: patch.color ?? get().penColor,
      penSize: patch.size ?? get().penSize
    })
    savePrefs(get())
  },
  setHighlighterColor(color) {
    set({ highlighterColor: color })
    savePrefs(get())
  },
  setShapeStyle(patch) {
    // fill darf bewusst null sein ("ohne Füllung") — ?? würde das mit "nicht gesetzt" verwechseln.
    set({
      shapeKind: patch.kind ?? get().shapeKind,
      shapeStroke: patch.stroke ?? get().shapeStroke,
      shapeFill: 'fill' in patch ? (patch.fill ?? null) : get().shapeFill,
      shapeWidth: patch.width ?? get().shapeWidth
    })
    savePrefs(get())
  },
  setSelection(ids) {
    // Eine Elementauswahl ersetzt eine Strichauswahl. Sonst bliebe nach einem Lasso eine
    // unsichtbare Strichauswahl aktiv, die beim nächsten Delete mitgelöscht würde.
    set({ selection: ids, selectedStrokes: [] })
  },
  setSelectedStrokes(ids) {
    set({ selectedStrokes: ids })
  },
  setEditing(id) {
    set({ editingId: id })
  },
  setViewport(next) {
    // Die Seite wächst wie bei OneNote nur nach unten/rechts — nach oben/links über den
    // Ursprung (0,0) hinaus zu scrollen würde nur leere Fläche zeigen, die es nie geben kann.
    const viewport = { ...next, tx: Math.min(next.tx, 0), ty: Math.min(next.ty, 0) }
    set({ viewport })
    const file = get().currentFile
    if (file) rememberViewport(file, viewport)
  },
  setNotice(text, key) {
    // Abgeschaltete Meldungen gar nicht erst zeigen — der Hinweis auf Strg+Z ist beim ersten Mal
    // nützlich und beim zwanzigsten nur noch im Weg.
    if (text && key && mutedNotices().includes(key)) return
    set({ notice: text, noticeKey: text ? (key ?? null) : null })
  },

  muteNotice(key) {
    const next = [...new Set([...mutedNotices(), key])]
    try {
      localStorage.setItem(MUTED_NOTICES, JSON.stringify(next))
    } catch {
      // Privater Modus o. ä. — dann bleibt die Meldung eben sichtbar.
    }
    set({ notice: null, noticeKey: null })
  },
  setBackground(background) {
    const page = get().page
    if (!page) return
    set({ page: { ...page, background }, dirty: true, rev: get().rev + 1 })
    if (saveTimer) clearTimeout(saveTimer)
    saveTimer = setTimeout(() => void get().save(), 800)
  },
  setActiveNotebook(path) {
    set({ activeNotebook: path, activeSection: null })
    rememberLast({ notebook: path, section: null })
  },
  setActiveSection(path) {
    set({ activeSection: path })
    rememberLast({ section: path })
  },
  setJustCreatedPage(file) {
    set({ justCreatedPage: file })
  },

  async startRecording() {
    if (get().recording || activeRecording) return
    const file = get().currentFile
    const section = get().sectionPath()
    const page = get().page
    if (!file || !section || !page) {
      get().setNotice('Öffne zuerst eine Seite, dann kannst du eine Aufnahme starten.')
      return
    }
    let handle: RecordingHandle
    try {
      handle = await beginRecording()
    } catch (err) {
      // Der Grund gehört in die Meldung: eine abgelehnte Freigabe, ein fehlendes Mikrofon und
      // ein von PulseAudio belegtes Gerät sehen sonst identisch aus und man sucht am falschen Ende.
      const name = err instanceof Error ? err.name : ''
      get().setNotice(
        name === 'NotAllowedError'
          ? 'Der Zugriff aufs Mikrofon wurde verweigert.'
          : name === 'NotFoundError'
            ? 'Es wurde kein Mikrofon gefunden.'
            : name === 'NotReadableError'
              ? 'Das Mikrofon wird gerade von einer anderen App benutzt.'
              : `Das Mikrofon konnte nicht gestartet werden (${err instanceof Error ? err.message : String(err)}).`
      )
      return
    }
    activeRecording = { handle, file, sectionPath: section }
    window.notes.notifyRecording(true)
    set({ recording: { file, sectionPath: section, pageTitle: page.title, startedAt: Date.now() } })
  },

  async stopRecording() {
    const rec = get().recording
    const current = activeRecording
    if (!rec || !current) return
    activeRecording = null
    set({ recording: null })
    window.notes.notifyRecording(false)

    let bytes: Uint8Array
    let ext: string
    try {
      ;({ bytes, ext } = await current.handle.stop())
    } catch {
      get().setNotice('Die Aufnahme konnte nicht beendet werden. Der Ton ist leider verloren.')
      return
    }
    if (!bytes.length) {
      get().setNotice('Die Aufnahme ist leer, vom Mikrofon kam kein Ton.')
      return
    }
    const durationSec = Math.round((Date.now() - rec.startedAt) / 1000)

    const asset = await window.notes.importAsset(current.sectionPath, bytes, ext).catch(() => null)
    if (!asset) {
      get().setNotice('Die Aufnahme konnte nicht gespeichert werden.')
      return
    }

    const el: AudioElement = {
      kind: 'audio',
      id: ulid(),
      x: 40,
      y: 40,
      z: 1,
      asset,
      duration: durationSec,
      created: new Date().toISOString()
    }

    // Ist die Seite, auf der die Aufnahme startete, noch dieselbe, die gerade offen ist, geht
    // es über den normalen Store-Weg (Undo, sofortige Anzeige). Sonst — inzwischen ist eine
    // andere Seite offen — wird direkt auf der Datei ergänzt, ohne die offene Seite anzurühren.
    const state = get()
    if (state.currentFile === current.file && state.page) {
      el.z = state.topZ()
      el.y = bottomEdge(state.page.elements) + 28
      state.addElements([el])
      return
    }

    try {
      const loaded = await window.notes.readPage(current.file)
      el.z = loaded.page.elements.reduce((max, e) => Math.max(max, e.z), 0) + 1
      el.y = bottomEdge(loaded.page.elements) + 28
      loaded.page.elements.push(el)
      await window.notes.writePage(current.file, loaded.page, loaded.mtimeMs)
      get().setNotice(`Aufnahme zu „${loaded.page.title}“ hinzugefügt.`)
    } catch {
      get().setNotice('Die Aufnahme ist fertig, konnte aber nicht auf der Seite gespeichert werden.')
    }
  }
}))
