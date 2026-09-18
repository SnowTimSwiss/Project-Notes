export const SCHEMA_VERSION = 1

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
  path: string
  color?: string
  sections: SectionNode[]
}

export interface VaultTree {
  root: string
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
}

export type VaultChange = { kind: 'tree' } | { kind: 'page'; file: string }

export interface SearchHit {
  file: string
  title: string
  notebook: string
  section: string
  /** Leer, wenn nur der Titel getroffen hat. */
  snippet: string
}

export interface PlatformApi {
  getVaultPath(): Promise<string | null>
  chooseVault(): Promise<string | null>
  readTree(): Promise<VaultTree | null>

  createNotebook(name: string): Promise<string>
  createSection(notebookPath: string, name: string): Promise<string>
  createPage(sectionPath: string, title: string): Promise<string>

  readPage(file: string): Promise<LoadedPage>
  writePage(file: string, page: Page, expectedMtimeMs: number | null): Promise<SaveResult>

  /** Legt Bytes inhaltsadressiert unter <Abschnitt>/assets ab und liefert den Dateinamen. */
  importAsset(sectionPath: string, bytes: Uint8Array, ext: string): Promise<string>
  /** Meldet dem Hauptprozess, ob gerade eine Tonaufnahme läuft — der fragt beim Fensterschliessen
   *  nach, statt eine laufende Aufnahme kommentarlos zu verwerfen. */
  notifyRecording(active: boolean): void
  /** Öffnet eine Anlage im Standardprogramm; liefert bei Misserfolg die Fehlermeldung. */
  openAsset(sectionPath: string, asset: string): Promise<string>
  /** Liest die Rohbytes einer Anlage — z.B. damit pdf.js eine PDF-Seite rastern kann. */
  readAsset(sectionPath: string, asset: string): Promise<Uint8Array>

  renameEntry(path: string, newName: string): Promise<string>
  /** Verschiebt eine Seite in einen anderen Abschnitt (auch über Notizbücher hinweg) — nimmt
   *  ihre referenzierten Anlagen mit. */
  movePage(file: string, targetSectionPath: string): Promise<string>
  /** Verschiebt in <Vault>/.trash statt zu löschen. */
  trashEntry(path: string): Promise<void>
  setOrder(containerPath: string, order: string[]): Promise<void>
  /** Setzt/löscht die Farbe eines Notizbuchs oder Abschnitts (null = Farbe entfernen). */
  setColor(path: string, color: string | null): Promise<void>
  search(query: string): Promise<SearchHit[]>

  onVaultChange(cb: (change: VaultChange) => void): () => void
  /**
   * Feuert, wenn die Grafikkarte zurückgesetzt wurde (Standby, GPU-Absturz) und der
   * Fensterinhalt neu aufgebaut werden muss. Canvas-Inhalte sind dann verloren.
   */
  onDisplayRestore(cb: () => void): () => void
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
