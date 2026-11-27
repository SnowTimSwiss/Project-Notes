import { getStroke } from 'perfect-freehand'
import type { Stroke } from '@shared/types.js'

export interface Viewport {
  tx: number
  ty: number
  zoom: number
}

export interface RawPoint {
  x: number
  y: number
  p: number
}

export function toScreen(v: Viewport, x: number, y: number): [number, number] {
  return [x * v.zoom + v.tx, y * v.zoom + v.ty]
}

export function toPage(v: Viewport, sx: number, sy: number): [number, number] {
  return [(sx - v.tx) / v.zoom, (sy - v.ty) / v.zoom]
}

export function flatten(points: RawPoint[]): number[] {
  const out: number[] = []
  for (const p of points) {
    out.push(round(p.x), round(p.y), Math.round(p.p * 1000) / 1000)
  }
  return out
}

function round(n: number): number {
  return Math.round(n * 100) / 100
}

export function bboxOf(flat: number[]): [number, number, number, number] {
  let minX = Infinity
  let minY = Infinity
  let maxX = -Infinity
  let maxY = -Infinity
  for (let i = 0; i < flat.length; i += 3) {
    minX = Math.min(minX, flat[i])
    maxX = Math.max(maxX, flat[i])
    minY = Math.min(minY, flat[i + 1])
    maxY = Math.max(maxY, flat[i + 1])
  }
  return [minX, minY, maxX, maxY]
}

function options(
  size: number,
  tool: Stroke['tool'],
  simulatePressure: boolean,
  last: boolean
): Parameters<typeof getStroke>[1] {
  return tool === 'highlighter'
    ? { size, thinning: 0, smoothing: 0.6, streamline: 0.5, simulatePressure: false, last }
    : { size, thinning: 0.62, smoothing: 0.52, streamline: 0.42, simulatePressure, last }
}

/**
 * Liefert die Hardware echten Druck? Ohne Varianz (z. B. Maus oder ein Stift ohne Drucksensor)
 * lässt perfect-freehand die Breite aus der Geschwindigkeit schätzen, statt flach zu zeichnen.
 */
function hasPressureVariance(pts: number[][]): boolean {
  if (pts.length < 4) return false
  const first = pts[0][2]
  return pts.some((p) => Math.abs(p[2] - first) > 0.02)
}

function outlineToPath(outline: number[][]): Path2D {
  const path = new Path2D()
  if (!outline.length) return path
  path.moveTo(outline[0][0], outline[0][1])
  for (let i = 1; i < outline.length; i++) path.lineTo(outline[i][0], outline[i][1])
  path.closePath()
  return path
}

/**
 * Der Umriss eines Strichs in Bildschirmkoordinaten: Punkte durch die Viewport-Transformation
 * geschoben, Breite mit dem Zoom skaliert. Getrennt von drawStroke(), weil ihn zwei Ziele
 * brauchen — die Canvas beim Zeichnen und der SVG-Rasterer für den Assistenten.
 */
export function strokeOutline(
  stroke: Stroke,
  v: Viewport,
  opts: { simulatePressure?: boolean; last?: boolean } = {}
): number[][] {
  const pts: number[][] = []
  for (let i = 0; i < stroke.points.length; i += 3) {
    const [sx, sy] = toScreen(v, stroke.points[i], stroke.points[i + 1])
    pts.push([sx, sy, stroke.points[i + 2]])
  }
  if (!pts.length) return []

  const simulate = opts.simulatePressure ?? !hasPressureVariance(pts)
  return getStroke(
    pts,
    options(stroke.size * v.zoom, stroke.tool, simulate, opts.last ?? true)
  ) as number[][]
}

/**
 * Rendert in Bildschirmkoordinaten. So bleiben Striche beim Zoomen scharf, ohne dass wir eine
 * riesige Seiten-Canvas vorhalten müssten.
 */
export function drawStroke(
  ctx: CanvasRenderingContext2D,
  stroke: Stroke,
  v: Viewport,
  opts: { simulatePressure?: boolean; last?: boolean } = {}
): void {
  ctx.save()
  if (stroke.tool === 'highlighter') {
    ctx.globalCompositeOperation = 'multiply'
    ctx.globalAlpha = 0.38
  }
  ctx.fillStyle = stroke.color

  if (opts.simulatePressure === undefined && opts.last === undefined) {
    // Fertige Striche: Umriss nur einmal berechnen (in Seitenkoordinaten) und danach per
    // Transformation zeichnen. Das spart bei jedem Zoomen/Scrollen/neuen Strich die teure
    // perfect-freehand-Berechnung für sämtliche sichtbaren Striche.
    const path = cachedPath(stroke)
    if (path) {
      ctx.translate(v.tx, v.ty)
      ctx.scale(v.zoom, v.zoom)
      ctx.fill(path)
    }
  } else {
    const outline = strokeOutline(stroke, v, opts)
    if (outline.length) ctx.fill(outlineToPath(outline))
  }
  ctx.restore()
}

/**
 * Füllt den fertigen Umriss eines Strichs in der aktuellen Transformation des Kontexts (Seiten-
 * koordinaten). Ohne save/restore — für den Kachel-Cache, der tausende Striche am Stück malt.
 * Setzt Deckkraft und Mischmodus nach dem Strich wieder zurück.
 */
export function paintStroke(ctx: CanvasRenderingContext2D, stroke: Stroke): void {
  const path = cachedPath(stroke)
  if (!path) return
  ctx.fillStyle = stroke.color
  if (stroke.tool === 'highlighter') {
    ctx.globalCompositeOperation = 'multiply'
    ctx.globalAlpha = 0.38
    ctx.fill(path)
    ctx.globalCompositeOperation = 'source-over'
    ctx.globalAlpha = 1
  } else {
    ctx.fill(path)
  }
}

const IDENTITY: Viewport = { tx: 0, ty: 0, zoom: 1 }
const pathCache = new WeakMap<Stroke, Path2D | null>()

function cachedPath(stroke: Stroke): Path2D | null {
  let path = pathCache.get(stroke)
  if (path === undefined) {
    const outline = strokeOutline(stroke, IDENTITY)
    path = outline.length ? outlineToPath(outline) : null
    pathCache.set(stroke, path)
  }
  return path
}

export function strokeIntersectsRect(
  stroke: Stroke,
  rect: { x0: number; y0: number; x1: number; y1: number }
): boolean {
  const [minX, minY, maxX, maxY] = stroke.bbox
  const pad = stroke.size
  return !(maxX + pad < rect.x0 || minX - pad > rect.x1 || maxY + pad < rect.y0 || minY - pad > rect.y1)
}

/** Verschiebt alle (x,y)-Paare eines flachen Punkte-Arrays um ein Delta — Druckwert bleibt. */
export function translatePoints(points: number[], dx: number, dy: number): number[] {
  const out = points.slice()
  for (let i = 0; i < out.length; i += 3) {
    out[i] += dx
    out[i + 1] += dy
  }
  return out
}

export function translateBbox(
  bbox: [number, number, number, number],
  dx: number,
  dy: number
): [number, number, number, number] {
  return [bbox[0] + dx, bbox[1] + dy, bbox[2] + dx, bbox[3] + dy]
}

/** Ray-Casting: liegt (x,y) innerhalb des Polygons aus Seitenkoordinaten? Für die Lasso-Auswahl. */
export function pointInPolygon(x: number, y: number, poly: [number, number][]): boolean {
  let inside = false
  for (let i = 0, j = poly.length - 1; i < poly.length; j = i++) {
    const [xi, yi] = poly[i]
    const [xj, yj] = poly[j]
    const intersects = yi > y !== yj > y && x < ((xj - xi) * (y - yi)) / (yj - yi) + xi
    if (intersects) inside = !inside
  }
  return inside
}

/** Trefferprüfung für den Radiergummi: Abstand eines Seitenpunkts zu den Stützpunkten. */
export function strokeHitsPoint(stroke: Stroke, x: number, y: number, radius: number): boolean {
  const [minX, minY, maxX, maxY] = stroke.bbox
  const pad = radius + stroke.size
  if (x < minX - pad || x > maxX + pad || y < minY - pad || y > maxY + pad) return false

  const limit = (radius + stroke.size / 2) ** 2
  for (let i = 0; i < stroke.points.length; i += 3) {
    const dx = stroke.points[i] - x
    const dy = stroke.points[i + 1] - y
    if (dx * dx + dy * dy <= limit) return true
  }
  return false
}
