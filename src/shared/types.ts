/**
 * Version des Dateiformats. 2: Striche liegen in Häppchen unter .strokes/ (siehe main/inkstore.ts),
 * die Seitendatei hat `strokes: []`. Version-1-Seiten werden weiter gelesen und beim nächsten
 * Speichern umgestellt.
 */
export const SCHEMA_VERSION = 2

export const PAGE_SUFFIX = '.page.json'

export type PageBackground = 'blank' | 'lines' | 'grid' | 'dots'

export interface TextElement {
  kind: 'text'
  id: string
  x: number
  y: number
  w: number
  z: number
  html: string
}

export interface ImageElement {
  kind: 'image'
  id: string
  x: number
  y: number
  w: number
  h: number
  z: number
  asset: string
  naturalW: number
  naturalH: number
}

/**
 * Eine PDF-Seite, gerastert erst zur Anzeigezeit. `asset` zeigt auf die ganze Original-PDF (eine
 * Datei fürs ganze Dokument), `page` auf die 1-basierte Seitenzahl darin — so braucht eine
 * mehrseitige PDF nur eine Datei im Vault statt einer Bilddatei pro Seite.
 */
export interface PdfPageElement {
  kind: 'pdf'
  id: string
  x: number
  y: number
  w: number
  h: number
  z: number
  asset: string
  page: number
}

export interface TableElement {
  kind: 'table'
  id: string
  x: number
  y: number
  z: number
  colWidths: number[]
  /** Zellinhalt läuft durch dieselbe sanitizeHtml-Whitelist wie Textblöcke. */
  rows: string[][]
}

/** Formen sind bewusst wenige, dafür die, die man beim Mitschreiben wirklich braucht. */
export type ShapeKind = 'rect' | 'rounded' | 'ellipse' | 'triangle' | 'diamond' | 'line' | 'arrow'

export interface ShapeElement {
  kind: 'shape'
  id: string
  x: number
  y: number
  w: number
  h: number
  z: number
  shape: ShapeKind
  stroke: string
  /** null = ohne Füllung; damit lässt sich eine Form als Rahmen über Text legen. */
  fill: string | null
  strokeWidth: number
  /** Nur Linie/Pfeil: Richtung wurde von rechts nach links bzw. von unten nach oben aufgezogen. */
  flipX?: boolean
  flipY?: boolean
}

/**
 * Datei, die sich nicht sinnvoll auf die Seite drucken lässt (Archiv, Tabelle, Tonaufnahme …).
 * Sie liegt als Anlage auf der Seite und öffnet sich per Doppelklick im Programm des Systems.
 */
export interface FileElement {
  kind: 'file'
  id: string
  x: number
  y: number
  z: number
  asset: string
  /** Originalname beim Einfügen — der Asset-Name ist nur ein Hash. */
  name: string
  /** Nur für die Anzeige; die Wahrheit steht in der Datei. */
  size: number
}

/**
 * Tonaufnahme, direkt in der App aufgenommen (siehe util/recording.ts) — nicht zu verwechseln
 * mit einer importierten Audiodatei, die als FileElement landet. `duration` ist nur eine
 * Anzeige-Schätzung aus der Aufnahmezeit; die Wahrheit steht in der Datei.
 */
export interface AudioElement {
  kind: 'audio'
  id: string
  x: number
  y: number
  z: number
  asset: string
  duration: number
  created: string
}

export type PageElement =
  | TextElement
  | ImageElement
  | PdfPageElement
  | TableElement
  | ShapeElement
  | FileElement
  | AudioElement

export type InkTool = 'pen' | 'highlighter'

export interface Stroke {
  id: string
  tool: InkTool
  color: string
  size: number
  /** Flache Tripel [x, y, pressure, …] — hält das JSON kompakt. */
  points: number[]
  bbox: [number, number, number, number]
}

export interface Page {
  v: number
  id: string
  title: string
  created: string
  modified: string
  background: PageBackground
  elements: PageElement[]
  strokes: Stroke[]
}

export interface PageRef {
  title: string
  /** Vault-relativer Pfad, immer mit "/" getrennt. */
  file: string
  modified: number
}

export interface SectionNode {
  name: string
  path: string
  color?: string
  pages: PageRef[]
  /**
   * Unterabschnitte — im Dateisystem schlicht Ordner im Ordner. Ein Abschnitt darf beides
   * haben: eigene Seiten und Untergruppen (OneNote nennt Letztere „Abschnittsgruppen“).
   */
  sections: SectionNode[]
}

export interface NotebookNode {
  name: string
  /** Speicherort-Kennung und Notizbuchname, z. B. „01J…/Mathe“. */
  path: string
  color?: string
  /** Zu welchem Speicherort das Notizbuch gehört — für die Gruppierung und die Herkunftsanzeige. */
  spaceId: string
  spaceName: string
  sections: SectionNode[]
}

/**
 * Ein Speicherort: ein Ordner auf der Platte (Nextcloud, Firmenserver, lokal …), der dem Programm
 * bekannt ist. Die Notizbücher aller Speicherorte erscheinen zusammen in einer Liste.
 */
export interface SpaceInfo {
  id: string
  name: string
  /** Absoluter Ordner, nur zur Anzeige — im Vault-Pfad steckt nur die Kennung. */
  path: string
  /** False, wenn der Ordner gerade nicht existiert (Mount fehlt, Server offline). */
  available: boolean
}

export interface VaultTree {
  spaces: SpaceInfo[]
  notebooks: NotebookNode[]
}

export interface LoadedPage {
  page: Page
  file: string
  mtimeMs: number
}

export interface SaveResult {
  mtimeMs: number
  /** Gesetzt, wenn eine fremde Fassung als Konfliktkopie gesichert wurde. */
  conflictFile?: string
  /** ID der Seite — neu vergeben, wenn eine alte Seite noch keine hatte. */
  id?: string
}

/**
 * Was sich seit dem letzten Speichern geändert hat: die Seite ohne Striche (klein) und nur die
 * neuen/geänderten bzw. gelöschten Striche. Spart dem Fenster das Kopieren aller Striche.
 */
export interface PageDelta {
  page: Omit<Page, 'strokes'>
  upserts: Stroke[]
  removes: string[]
}

/** Stand der Aktualisierung (siehe main/updater.ts). */
export type UpdateStatus =
  /** Selbst-Update wird im Hintergrund geladen. */
  | {
      kind: 'downloading'
      version: string
      percent: number
      transferred: number
      total: number
      bytesPerSecond: number
    }
  /** Selbst-Update geladen. AppImage/Windows installieren beim Beenden, deb/rpm auf Klick.
   *  `error`: der letzte Installationsversuch ist gescheitert (z. B. Passwort abgebrochen). */
  | { kind: 'ready'; version: string; needsPassword?: boolean; error?: string }
  /** deb/rpm wird gerade installiert: erst Passwortabfrage, dann die Paketverwaltung. */
  | { kind: 'installing'; version: string; phase: 'auth' | 'install' }
  /** deb/rpm ist installiert; die neue Version läuft nach einem Neustart. */
  | { kind: 'installed'; version: string }
  /** Neue Version für deb/rpm/Flatpak — die Paketverwaltung bzw. ein Download installiert sie. */
  | { kind: 'available'; version: string; url: string; how: 'download' | 'flatpak' }

export type VaultChange = { kind: 'tree' } | { kind: 'page'; file: string }

export interface SearchHit {
  file: string
  title: string
  space: string
  notebook: string
  section: string
  /** Leer, wenn nur der Titel getroffen hat. */
  snippet: string
}

/* ---------- KI-Assistent ---------- */

/**
 * Transkription eines Handschrift-Blocks. Liegt als Sidecar `<Seite>.ink.json` neben der Seite,
 * damit sie über Nextcloud mitsynchronisiert (jedes Gerät transkribiert nur einmal) und die
 * Seitendatei selbst frei von abgeleiteten Daten bleibt.
 */
export interface InkTranscript {
  /** Kürzel aus groupInk() — nur zur Orientierung, entscheidend ist der Hash. */
  handle: string
  /** Über die beteiligten Striche gebildet; stimmt er nicht mehr, ist die Tinte verändert. */
  hash: string
  bbox: [number, number, number, number]
  /** Lesbare Schrift oder eine Zeichnung? Bei 'drawing' steht in text eine kurze Beschreibung. */
  kind: 'text' | 'drawing'
  text: string
  model: string
  at: string
}

export interface InkCache {
  v: number
  blocks: InkTranscript[]
}

export const INK_SUFFIX = '.ink.json'


/**
 * Ein eingerichtetes Modell. Man legt sich mehrere an — „gemma4 hier", „Ollama Cloud",
 * „Groq" — und schaltet im Chat zwischen ihnen um, statt in den Einstellungen Adresse und
 * Modellnamen umzuschreiben, nur weil der Laptop gerade am Strom hängt oder nicht.
 *
 * `provider` bestimmt allein das Protokoll: Ollama lokal und Ollama Cloud sind beide 'ollama'
 * und unterscheiden sich nur in baseUrl und Schlüssel.
 */
export interface AiProfile {
  id: string
  label: string
  provider: 'ollama' | 'openai'
  baseUrl: string
  model: string
  /** Leer = `model` liest auch Handschrift und Skizzen. */
  visionModel?: string
  /**
   * Nur im Hauptprozess belegt. Was in den Renderer geht, hat hier immer `undefined` — wer einen
   * Schlüssel hinterlegt hat, erkennt das an `hasKey`. So liegt der Schlüssel nie im Fenster.
   */
  apiKey?: string
  hasKey?: boolean
}

/** Einstellungen des Assistenten; die Wahrheit liegt in settings.json im Hauptprozess. */
export interface AiSettings {
  profiles: AiProfile[]
  /** id des Profils, mit dem gefragt wird. */
  activeId: string
}

/**
 * Was während eines Laufs vom Hauptprozess ins Panel gestreamt wird. `tool`/`toolDone` sind
 * absichtlich sichtbar: man soll sehen, welche Seiten das Modell angefasst hat.
 */
export type AiEvent =
  | { t: 'delta'; text: string }
  | { t: 'tool'; id: string; name: string; label: string; detail: string }
  | { t: 'toolDone'; id: string; ok: boolean; summary: string; detail: string }
  /** Der Lauf hat etwas im Vault verändert — das Panel bietet daraufhin „zurücknehmen" an. */
  | { t: 'changed'; count: number }
  | { t: 'done' }
  | { t: 'error'; message: string }

/** Ein Schritt aus „Assistent testen" in den Einstellungen. */
export interface AiProbeStep {
  name: string
  ok: boolean
  detail: string
}

/** Anfrage des Hauptprozesses an den Renderer (Rastern, Ändern der offenen Seite). */
export interface AiInvokeRequest {
  id: number
  kind: string
  payload: Record<string, unknown>
}

export interface AiInvokeResult {
  id: number
  ok: boolean
  value?: unknown
  error?: string
}

/**
 * Was bei jeder Frage aus dem Panel mitgeht. Mehr als nur die offene Datei: ohne den sichtbaren
 * Ausschnitt, die Auswahl und das seit der letzten Frage Geänderte müsste das Modell bei „was ist
 * das hier?" und „und jetzt?" erst raten, dass es nachsehen soll — und wüsste dann immer noch
 * nicht, worauf.
 */
export interface AskContext {
  file?: string
  title?: string
  /** Sichtbarer Bereich in Seitenkoordinaten, direkt als view_page-region verwendbar. */
  view?: [number, number, number, number]
  zoom?: number
  tool?: string
  /** Kürzel dessen, was im sichtbaren Bereich liegt, und wie viel ausserhalb davon liegt. */
  visibleHandles?: string[]
  hidden?: number
  /** Ausgewählte Elemente als Kürzel (t1, ink2 …). */
  selection?: string[]
  selectedStrokes?: number
  /** Tintenblöcke der ausgewählten Striche. */
  selectedInk?: string[]
  editing?: string | null
  /** Was sich seit der vorigen Frage auf dieser Seite getan hat. */
  changes?: { added: string[]; changed: string[]; removed: string[] }
}

export interface PlatformApi {
  readTree(): Promise<VaultTree>
  /** Öffnet die Ordnerwahl und hängt den gewählten Ordner als Speicherort an. */
  addSpace(): Promise<SpaceInfo | null>
  renameSpace(id: string, name: string): Promise<void>
  /** Nimmt den Speicherort nur aus der Liste — die Dateien bleiben, wo sie sind. */
  removeSpace(id: string): Promise<void>

  createNotebook(name: string, spaceId: string): Promise<string>
  createSection(notebookPath: string, name: string): Promise<string>
  createPage(sectionPath: string, title: string): Promise<string>

  readPage(file: string): Promise<LoadedPage>
  writePage(file: string, page: Page, expectedMtimeMs: number | null): Promise<SaveResult>
  writePageDelta(file: string, delta: PageDelta, expectedMtimeMs: number | null): Promise<SaveResult>

  /** Legt Bytes inhaltsadressiert unter <Abschnitt>/assets ab und liefert den Dateinamen. */
  importAsset(sectionPath: string, bytes: Uint8Array, ext: string): Promise<string>
  /** Meldet dem Hauptprozess, ob gerade eine Tonaufnahme läuft — der fragt beim Fensterschliessen
   *  nach, statt eine laufende Aufnahme kommentarlos zu verwerfen. */
  notifyRecording(active: boolean): void
  /** Öffnet eine Anlage im Standardprogramm; liefert bei Misserfolg die Fehlermeldung. */
  openAsset(sectionPath: string, asset: string): Promise<string>
  /** Liest die Rohbytes einer Anlage — z.B. damit pdf.js eine PDF-Seite rastern kann. */
  readAsset(sectionPath: string, asset: string): Promise<Uint8Array>
  assetSize(sectionPath: string, asset: string): Promise<number>
  /** Bytes [start, end) einer Anlage. */
  readAssetRange(sectionPath: string, asset: string, start: number, end: number): Promise<Uint8Array>

  renameEntry(path: string, newName: string): Promise<string>
  /** Verschiebt eine Seite in einen anderen Abschnitt (auch über Notizbücher hinweg) — nimmt
   *  ihre referenzierten Anlagen mit. */
  movePage(file: string, targetSectionPath: string): Promise<string>
  /** Verschiebt ein ganzes Notizbuch in einen anderen Speicherort; liefert den neuen Pfad. */
  moveNotebook(path: string, spaceId: string): Promise<string>
  /** Fragt nach einem Ziel und schreibt das Notizbuch als .projectnotes; null = abgebrochen. */
  exportNotebook(path: string): Promise<string | null>
  /** Fragt nach einer .projectnotes-Datei und legt sie als neues Notizbuch an; null = abgebrochen. */
  importNotebook(spaceId: string): Promise<string | null>
  /** Fragt nach einem Ziel und schreibt die Seitenbilder (PNG-data:-URLs) als PDF; null = abgebrochen. */
  savePdf(name: string, images: string[]): Promise<string | null>
  /** Meldungen des Hauptprozesses (z. B. „Notizbuch importiert"). */
  onNotice(cb: (text: string) => void): () => void
  onUpdateStatus(cb: (status: UpdateStatus) => void): () => void
  /** Neu starten und das geladene Update installieren. */
  installUpdate(): Promise<void>
  /** Nach einem installierten deb/rpm-Update die App neu starten. */
  restartApp(): Promise<void>
  /** Download-Seite der neuen Version im Browser öffnen. */
  openUpdate(): Promise<void>
  /** Verschiebt in <Vault>/.trash statt zu löschen. */
  trashEntry(path: string): Promise<void>
  setOrder(containerPath: string, order: string[]): Promise<void>
  /** Setzt/löscht die Farbe eines Notizbuchs oder Abschnitts (null = Farbe entfernen). */
  setColor(path: string, color: string | null): Promise<void>
  search(query: string): Promise<SearchHit[]>
  /** Alle getaggten Zeilen im Vault (Aufgaben, Wichtig, Frage …). */
  listTags(): Promise<import('./tags.js').TagEntry[]>
  /** Setzt das Tag einer Zeile auf einer (geschlossenen) Seite — z. B. Aufgabe abhaken. */
  setTag(file: string, elId: string, index: number, tag: import('./tags.js').TagId): Promise<boolean>

  onVaultChange(cb: (change: VaultChange) => void): () => void
  /**
   * Feuert, wenn die Grafikkarte zurückgesetzt wurde (Standby, GPU-Absturz) und der
   * Fensterinhalt neu aufgebaut werden muss. Canvas-Inhalte sind dann verloren.
   */
  onDisplayRestore(cb: () => void): () => void

  /* ---------- KI ---------- */

  aiAsk(prompt: string, context: AskContext): Promise<void>
  aiCancel(): void
  /** Verwirft den Gesprächsverlauf im Hauptprozess — und damit auch das Rücknahme-Protokoll. */
  aiReset(): void
  /** Nimmt alles zurück, was die letzte Antwort im Vault verändert hat. Liefert Stichworte dazu. */
  aiUndo(): Promise<string[]>
  onAiEvent(cb: (event: AiEvent) => void): () => void
  /**
   * Meldet den Handler an, mit dem der Hauptprozess Dinge im Renderer erledigen lässt — rastern
   * und Änderungen an der offenen Seite. Gibt eine Abmeldefunktion zurück.
   */
  onAiInvoke(handler: (kind: string, payload: Record<string, unknown>) => Promise<unknown>): () => void
  /** Ohne Schlüssel — siehe AiProfile.apiKey. */
  aiGetSettings(): Promise<AiSettings>
  /**
   * Schreibt die Profile zurück. Ein Profil, dessen `apiKey` `undefined` ist, behält den
   * gespeicherten Schlüssel; '' löscht ihn.
   */
  aiSetSettings(next: AiSettings): Promise<void>
  /** Schaltet das aktive Modell um — der kurze Weg aus dem Chat heraus. */
  aiSetActive(id: string): Promise<void>
  /** Modellnamen, die der Dienst anbietet; ohne id für das aktive Profil. */
  aiListModels(profileId?: string): Promise<string[]>
  /** Prüft ein Profil: Antwort, Werkzeuge, Bilder. */
  aiProbe(profileId: string): Promise<AiProbeStep[]>
}

export function newPage(title: string): Page {
  const now = new Date().toISOString()
  return {
    v: SCHEMA_VERSION,
    id: '',
    title,
    created: now,
    modified: now,
    background: 'lines',
    elements: [],
    strokes: []
  }
}
