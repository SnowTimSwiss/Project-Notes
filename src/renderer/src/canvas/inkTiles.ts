import type { Stroke } from '@shared/types.js'
import { paintStroke, strokeIntersectsRect, type Viewport } from './ink.js'

/**
 * Kachel-Cache für die fertigen Striche.
 *
 * Vorher wurde bei jedem Scroll- und Zoomschritt jeder sichtbare Strich neu gefüllt. Auf einer
 * vollgeschriebenen Seite sind das tausende Pfade pro Bild, und das Scrollen ruckelte. Jetzt
 * werden die Striche einmal in Kacheln gemalt. Beim Scrollen werden nur noch die fertigen Kacheln
 * verschoben, neu gemalt werden bloss die Kacheln, die frisch ins Bild kommen.
 *
 * Die Kacheln gelten für eine Zoomstufe (`base`). Während gezoomt wird, werden die vorhandenen
 * Kacheln skaliert (kurz etwas unscharf), und nach dem Zoomen (`rebase`) wird scharf neu gemalt.
 * Das Gitter hängt nur am Zoom, nicht an der Verschiebung, deshalb bleiben die Kacheln beim
 * Scrollen gültig.
 */

/** Kantenlänge einer Kachel in CSS-Pixeln. */
const TILE = 512
/** Speicherbudget für alle Kacheln zusammen (Bytes). */
const BUDGET = 160 * 1024 * 1024
/** Weicht der Zoom stärker als um diesen Faktor von der Kachelstufe ab, wird sofort neu gemalt. */
const MAX_SCALE_DRIFT = 2

interface Tile {
  canvas: HTMLCanvasElement
  ix: number
  iy: number
  used: number
}

type Rect = { x0: number; y0: number; x1: number; y1: number }

export class InkTiles {
  private tiles = new Map<string, Tile>()
  /** Kacheln, auf denen nichts liegt, damit sie nicht in jedem Bild neu geprüft werden. */
  private empty = new Set<string>()
  private strokes: Stroke[] = []
  private base = 0
  private dpr = 1
  private clock = 0

  /** Zoomstufe, für die die Kacheln gemalt sind (0 = noch keine). */
  get baseZoom(): number {
    return this.base
  }

  /** Neue Strichliste übernehmen und nur die betroffenen Kacheln verwerfen. */
  setStrokes(next: Stroke[]): void {
    const prev = this.strokes
    if (next === prev) return
    this.strokes = next

    // Typischer Fall beim Schreiben: hinten ein Strich dazu. Den direkt in die Kacheln malen.
    if (next.length > prev.length && prev.every((s, i) => s === next[i])) {
      for (let i = prev.length; i < next.length; i++) this.paintInto(next[i])
      return
    }

    // Sonst (Radieren, Verschieben, Rückgängig): geänderte Striche suchen und nur dort neu malen.
    const before = new Set(prev)
    const after = new Set(next)
    const dirty: Stroke[] = []
    for (const s of prev) if (!after.has(s)) dirty.push(s)
    for (const s of next) if (!before.has(s)) dirty.push(s)
    if (!dirty.length || dirty.length > 400) {
      // Nur umsortiert (z. B. Reihenfolge) oder sehr viel auf einmal: alles verwerfen.
      this.reset()
      return
    }
    for (const [key, tile] of this.tiles) {
      const rect = this.tileRect(tile.ix, tile.iy)
      if (dirty.some((s) => strokeIntersectsRect(s, rect))) this.tiles.delete(key)
    }
    this.dropEmpty(dirty)
  }

  /** Kacheln für eine neue Zoomstufe: alles verwerfen, beim nächsten draw() wird neu gemalt. */
  rebase(zoom: number, dpr: number): void {
    if (zoom === this.base && dpr === this.dpr) return
    this.base = zoom
    this.dpr = dpr
    this.reset()
  }

  /** Alles verwerfen (z. B. nach einem GPU-Reset, der Canvas-Inhalte löscht). */
  reset(): void {
    this.tiles.clear()
    this.empty.clear()
  }

  /**
   * Malt den sichtbaren Ausschnitt auf ctx (Transformation wird hier gesetzt). Liefert false, wenn
   * mit skalierten Kacheln gemalt wurde. Dann sollte bald rebase() + draw() folgen.
   */
  draw(ctx: CanvasRenderingContext2D, v: Viewport, w: number, h: number, dpr: number): boolean {
    if (!this.base || dpr !== this.dpr) this.rebase(v.zoom, dpr)
    const drift = v.zoom / this.base
    if (drift > MAX_SCALE_DRIFT || drift < 1 / MAX_SCALE_DRIFT) this.rebase(v.zoom, dpr)

    const k = v.zoom / this.base
    const z = this.base
    ctx.setTransform(1, 0, 0, 1, 0, 0)
    ctx.clearRect(0, 0, ctx.canvas.width, ctx.canvas.height)
    ctx.imageSmoothingEnabled = k !== 1

    // Sichtbarer Bereich in Seitenkoordinaten → Kachelindizes auf der Kachelstufe.
    const px0 = -v.tx / v.zoom
    const py0 = -v.ty / v.zoom
    const px1 = (w - v.tx) / v.zoom
    const py1 = (h - v.ty) / v.zoom
    const ix0 = Math.floor((px0 * z) / TILE)
    const iy0 = Math.floor((py0 * z) / TILE)
    const ix1 = Math.floor((px1 * z) / TILE)
    const iy1 = Math.floor((py1 * z) / TILE)

    const now = ++this.clock
    const size = TILE * k * dpr
    for (let iy = iy0; iy <= iy1; iy++) {
      for (let ix = ix0; ix <= ix1; ix++) {
        const tile = this.tile(ix, iy)
        if (!tile) continue
        tile.used = now
        const sx = (ix * TILE * k + v.tx) * dpr
        const sy = (iy * TILE * k + v.ty) * dpr
        if (k === 1) {
          // Auf ganze Gerätepixel setzen, sonst wird beim Verschieben interpoliert und alles leicht weich.
          ctx.drawImage(tile.canvas, Math.round(sx), Math.round(sy))
        } else {
          ctx.drawImage(tile.canvas, sx, sy, size, size)
        }
      }
    }
    this.evict(now)
    return k === 1
  }

  /** Seitenrechteck einer Kachel auf der aktuellen Stufe. */
  private tileRect(ix: number, iy: number): Rect {
    const span = TILE / this.base
    return { x0: ix * span, y0: iy * span, x1: (ix + 1) * span, y1: (iy + 1) * span }
  }

  /** Kachel aus dem Cache holen oder malen. null, wenn auf der Kachel kein Strich liegt. */
  private tile(ix: number, iy: number): Tile | null {
    const key = `${ix},${iy}`
    const cached = this.tiles.get(key)
    if (cached) return cached
    if (this.empty.has(key)) return null

    const rect = this.tileRect(ix, iy)
    const hits = this.strokes.filter((s) => strokeIntersectsRect(s, rect))
    if (!hits.length) {
      this.empty.add(key)
      return null
    }

    const canvas = document.createElement('canvas')
    canvas.width = Math.ceil(TILE * this.dpr)
    canvas.height = Math.ceil(TILE * this.dpr)
    const ctx = canvas.getContext('2d')
    if (!ctx) return null
    this.prepare(ctx, ix, iy)
    for (const s of hits) paintStroke(ctx, s)

    const tile: Tile = { canvas, ix, iy, used: this.clock }
    this.tiles.set(key, tile)
    return tile
  }

  private prepare(ctx: CanvasRenderingContext2D, ix: number, iy: number): void {
    const s = this.dpr * this.base
    ctx.setTransform(s, 0, 0, s, -ix * TILE * this.dpr, -iy * TILE * this.dpr)
  }

  /** Einen neuen Strich in alle schon vorhandenen Kacheln malen, die er berührt. */
  private paintInto(stroke: Stroke): void {
    for (const tile of this.tiles.values()) {
      if (!strokeIntersectsRect(stroke, this.tileRect(tile.ix, tile.iy))) continue
      const ctx = tile.canvas.getContext('2d')
      if (!ctx) continue
      this.prepare(ctx, tile.ix, tile.iy)
      paintStroke(ctx, stroke)
    }
    // Bisher leere Kacheln entstehen beim nächsten draw() neu, dann mit dem neuen Strich.
    this.dropEmpty([stroke])
  }

  private dropEmpty(strokes: Stroke[]): void {
    for (const key of this.empty) {
      const [ix, iy] = key.split(',').map(Number)
      const rect = this.tileRect(ix, iy)
      if (strokes.some((s) => strokeIntersectsRect(s, rect))) this.empty.delete(key)
    }
  }

  /** Älteste, gerade nicht sichtbare Kacheln freigeben, sobald das Budget überschritten ist. */
  private evict(now: number): void {
    if (this.empty.size > 5000) this.empty.clear()
    const bytes = TILE * TILE * this.dpr * this.dpr * 4
    const max = Math.max(24, Math.floor(BUDGET / bytes))
    if (this.tiles.size <= max) return
    const old = [...this.tiles].filter(([, t]) => t.used !== now).sort((a, b) => a[1].used - b[1].used)
    for (const [key] of old.slice(0, this.tiles.size - max)) this.tiles.delete(key)
  }
}
