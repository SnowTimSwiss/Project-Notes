import type { ShapeElement, ShapeKind } from '@shared/types.js'
import { useStore } from '../store.js'
import { startGroupDrag } from '../util/groupDrag.js'

interface Props {
  el: ShapeElement
  selected: boolean
}

/** Mindestgröße beim Aufziehen und Skalieren — darunter wäre eine Form nicht mehr greifbar. */
export const MIN_SHAPE = 12

/**
 * Geometrie einer Form im eigenen Pixelraster (0,0 bis w,h). Bewusst ohne viewBox-Skalierung:
 * ein gestrecktes viewBox würde auch die Linienstärke verzerren.
 *
 * Exportiert, weil der Rasterer für den KI-Assistenten (canvas/rasterize.tsx) dieselben Formen
 * zeichnen muss — nachgebaut würden die beiden über kurz oder lang auseinanderlaufen und das
 * Modell sähe etwas anderes als der Mensch.
 */
export function geometry(
  shape: ShapeKind,
  w: number,
  h: number,
  inset: number,
  flipX = false,
  flipY = false
): React.ReactNode {
  const x0 = inset
  const y0 = inset
  const x1 = Math.max(inset, w - inset)
  const y1 = Math.max(inset, h - inset)
  const cx = w / 2
  const cy = h / 2

  switch (shape) {
    case 'rect':
      return <rect x={x0} y={y0} width={x1 - x0} height={y1 - y0} />
    case 'rounded':
      return (
        <rect
          x={x0}
          y={y0}
          width={x1 - x0}
          height={y1 - y0}
          rx={Math.min(18, (x1 - x0) / 4, (y1 - y0) / 4)}
        />
      )
    case 'ellipse':
      return <ellipse cx={cx} cy={cy} rx={Math.max(1, cx - inset)} ry={Math.max(1, cy - inset)} />
    case 'triangle':
      return <polygon points={`${cx},${y0} ${x1},${y1} ${x0},${y1}`} />
    case 'diamond':
      return <polygon points={`${cx},${y0} ${x1},${cy} ${cx},${y1} ${x0},${cy}`} />
    case 'line': {
      // Start = Punkt, an dem das Ziehen begann; Ende = gegenüberliegende Ecke.
      const sx = flipX ? x1 : x0
      const sy = flipY ? y0 : y1
      const ex = flipX ? x0 : x1
      const ey = flipY ? y1 : y0
      return <line x1={sx} y1={sy} x2={ex} y2={ey} />
    }
    case 'arrow': {
      // Pfeil zeigt vom Ziehbeginn zur Zielecke. Gerechnet wird in Bildschirmkoordinaten
      // (y wächst nach unten) — sonst landet die Spitze woanders als der Schaft.
      const ax = flipX ? x1 : x0
      const ay = flipY ? y0 : y1
      const tx = flipX ? x0 : x1
      const ty = flipY ? y1 : y0
      const len = Math.hypot(tx - ax, ty - ay) || 1
      const head = Math.min(24, len / 3)
      const ux = (tx - ax) / len
      const uy = (ty - ay) / len
      // Fusspunkt der Spitze und die Senkrechte dazu.
      const bx = tx - ux * head
      const by = ty - uy * head
      const nx = -uy * head * 0.42
      const ny = ux * head * 0.42
      return (
        <>
          <line x1={ax} y1={ay} x2={bx} y2={by} />
          <polyline points={`${bx + nx},${by + ny} ${tx},${ty} ${bx - nx},${by - ny}`} fill="none" />
        </>
      )
    }
  }
}

type Pt = { x: number; y: number }

/** Linie/Pfeil: Anfangs- und Endpunkt in Seitenkoordinaten (so wie geometry() sie zeichnet). */
export function endpoints(el: ShapeElement): { start: Pt; end: Pt } {
  const i = el.strokeWidth / 2
  const left = el.x + i
  const right = el.x + Math.max(i, el.w - i)
  const top = el.y + i
  const bottom = el.y + Math.max(i, el.h - i)
  return {
    start: { x: el.flipX ? right : left, y: el.flipY ? top : bottom },
    end: { x: el.flipX ? left : right, y: el.flipY ? bottom : top }
  }
}

/** Umkehrung von endpoints(): Rahmen und Richtung aus zwei Punkten. */
export function boxFromEndpoints(
  start: Pt,
  end: Pt,
  strokeWidth: number
): Pick<ShapeElement, 'x' | 'y' | 'w' | 'h' | 'flipX' | 'flipY'> {
  const i = strokeWidth / 2
  return {
    x: Math.round(Math.min(start.x, end.x) - i),
    y: Math.round(Math.min(start.y, end.y) - i),
    // Eine Linie darf ganz flach sein — anders als bei Rechteck & Co. gibt es keine Mindesthöhe,
    // sonst liesse sich keine waagrechte oder senkrechte Linie ziehen.
    w: Math.max(Math.round(strokeWidth), Math.round(Math.abs(end.x - start.x) + strokeWidth)),
    h: Math.max(Math.round(strokeWidth), Math.round(Math.abs(end.y - start.y) + strokeWidth)),
    flipX: end.x < start.x,
    flipY: end.y > start.y
  }
}

/** Mit gedrückter Umschalttaste rastet die Richtung auf Vielfache von 45° ein. */
function snap45(anchor: Pt, p: Pt): Pt {
  const dx = p.x - anchor.x
  const dy = p.y - anchor.y
  const len = Math.hypot(dx, dy)
  const angle = Math.round(Math.atan2(dy, dx) / (Math.PI / 4)) * (Math.PI / 4)
  return { x: anchor.x + Math.cos(angle) * len, y: anchor.y + Math.sin(angle) * len }
}

/** Formen ohne Füllung sind nur eine dünne Linie — der Trefferbereich muss breiter sein. */
const HIT_WIDTH = 14

/**
 * Dieselbe Geometrie ohne Element dahinter — für die Vorschau beim Aufziehen und für die
 * Schaltflächen im Menüband, die dadurch genau das zeigen, was der nächste Zug ergibt.
 */
export function ShapePreview({
  shape,
  w,
  h,
  stroke,
  fill,
  strokeWidth,
  flipX,
  flipY
}: {
  shape: ShapeKind
  w: number
  h: number
  stroke: string
  fill: string | null
  strokeWidth: number
  flipX?: boolean
  flipY?: boolean
}): React.ReactElement {
  const open = shape === 'line' || shape === 'arrow'
  return (
    <svg className="shape-preview" width={Math.max(1, w)} height={Math.max(1, h)}>
      <g
        fill={open ? 'none' : (fill ?? 'none')}
        stroke={stroke}
        strokeWidth={strokeWidth}
        strokeLinejoin="round"
        strokeLinecap="round"
      >
        {geometry(shape, w, h, strokeWidth / 2, flipX, flipY)}
      </g>
    </svg>
  )
}

export function ShapeBlock({ el, selected }: Props): React.ReactElement {
  const commit = useStore((s) => s.commit)
  const patchEl = useStore((s) => s.patchEl)
  const setSelection = useStore((s) => s.setSelection)

  const drag = (e: React.PointerEvent): void => {
    if (e.pointerType === 'pen' || e.button !== 0) return
    e.stopPropagation()
    if (!useStore.getState().selection.includes(el.id)) setSelection([el.id])
    startGroupDrag(e, el.id, useStore.getState().viewport.zoom)
  }

  const resize = (e: React.PointerEvent): void => {
    if (e.pointerType === 'pen' || e.button !== 0) return
    e.stopPropagation()
    const before = { w: el.w, h: el.h }
    const origin = { x: e.clientX, y: e.clientY }
    let latest = before

    const zoom = useStore.getState().viewport.zoom

    const move = (ev: PointerEvent): void => {
      latest = {
        w: Math.max(MIN_SHAPE, Math.round(before.w + (ev.clientX - origin.x) / zoom)),
        h: Math.max(MIN_SHAPE, Math.round(before.h + (ev.clientY - origin.y) / zoom))
      }
      patchEl(el.id, latest)
    }
    const up = (): void => {
      window.removeEventListener('pointermove', move)
      window.removeEventListener('pointerup', up)
      if (latest.w !== before.w || latest.h !== before.h) {
        commit([{ t: 'updEl', id: el.id, before, after: latest }])
      }
    }
    window.addEventListener('pointermove', move)
    window.addEventListener('pointerup', up)
  }

  /** Ein Ende einer Linie/eines Pfeils ziehen; das andere bleibt stehen. */
  const dragEnd = (which: 'start' | 'end') => (e: React.PointerEvent): void => {
    if (e.pointerType === 'pen' || e.button !== 0) return
    e.stopPropagation()
    const zoom = useStore.getState().viewport.zoom
    const before = { x: el.x, y: el.y, w: el.w, h: el.h, flipX: el.flipX ?? false, flipY: el.flipY ?? false }
    const ends = endpoints(el)
    const fixed = which === 'start' ? ends.end : ends.start
    const grabbed = ends[which]
    const origin = { x: e.clientX, y: e.clientY }
    let latest = before

    const move = (ev: PointerEvent): void => {
      let p = { x: grabbed.x + (ev.clientX - origin.x) / zoom, y: grabbed.y + (ev.clientY - origin.y) / zoom }
      if (ev.shiftKey) p = snap45(fixed, p)
      const box = boxFromEndpoints(which === 'start' ? p : fixed, which === 'start' ? fixed : p, el.strokeWidth)
      latest = { ...box, flipX: box.flipX ?? false, flipY: box.flipY ?? false }
      patchEl(el.id, latest)
    }
    const up = (): void => {
      window.removeEventListener('pointermove', move)
      window.removeEventListener('pointerup', up)
      if (JSON.stringify(latest) !== JSON.stringify(before)) {
        commit([{ t: 'updEl', id: el.id, before, after: latest }])
      }
    }
    window.addEventListener('pointermove', move)
    window.addEventListener('pointerup', up)
  }

  const inset = el.strokeWidth / 2
  const open = el.shape === 'line' || el.shape === 'arrow'
  const local = open ? endpoints({ ...el, x: 0, y: 0 }) : null

  return (
    <div
      className={`shape-block${selected ? ' is-selected' : ''}${open ? ' is-open' : ''}`}
      style={{ left: el.x, top: el.y, width: el.w, height: el.h, zIndex: el.z }}
      data-el-id={el.id}
      onPointerDown={drag}
    >
      <svg width={el.w} height={el.h}>
        <g
          className="shape-paint"
          fill={open ? 'none' : (el.fill ?? 'none')}
          stroke={el.stroke}
          strokeWidth={el.strokeWidth}
          strokeLinejoin="round"
          strokeLinecap="round"
        >
          {geometry(el.shape, el.w, el.h, inset, el.flipX, el.flipY)}
        </g>
        {/* Unsichtbare, dicke Kopie: fängt Klicks nahe der Kontur ein, lässt aber die leere
            Mitte einer ungefüllten Form durch — sonst käme man an den Text darunter nie heran. */}
        <g
          className="shape-hit"
          fill="none"
          stroke="transparent"
          strokeWidth={Math.max(HIT_WIDTH, el.strokeWidth)}
          strokeLinejoin="round"
        >
          {geometry(el.shape, el.w, el.h, inset, el.flipX, el.flipY)}
        </g>
      </svg>
      {selected && local && (
        <>
          <div
            className="shape-end"
            style={{ left: local.start.x, top: local.start.y }}
            onPointerDown={dragEnd('start')}
            title="Anfang verschieben (Umschalt: 45°)"
          />
          <div
            className="shape-end"
            style={{ left: local.end.x, top: local.end.y }}
            onPointerDown={dragEnd('end')}
            title="Ende verschieben (Umschalt: 45°)"
          />
        </>
      )}
      {selected && !open && <div className="shape-resize" onPointerDown={resize} title="Grösse ändern" />}
    </div>
  )
}

export function newShape(
  shape: ShapeKind,
  box: { x: number; y: number; w: number; h: number },
  z: number,
  style: { stroke: string; fill: string | null; strokeWidth: number },
  id: string,
  flip?: { flipX: boolean; flipY: boolean }
): ShapeElement {
  const open = shape === 'line' || shape === 'arrow'
  return {
    ...(open && flip?.flipX ? { flipX: true } : {}),
    ...(open && flip?.flipY ? { flipY: true } : {}),
    kind: 'shape',
    id,
    x: Math.round(box.x),
    y: Math.round(box.y),
    // Linien dürfen flach sein (waagrecht/senkrecht), andere Formen brauchen eine greifbare Grösse.
    w: Math.max(open ? Math.round(style.strokeWidth) : MIN_SHAPE, Math.round(box.w)),
    h: Math.max(open ? Math.round(style.strokeWidth) : MIN_SHAPE, Math.round(box.h)),
    z,
    shape,
    stroke: style.stroke,
    fill: style.fill,
    strokeWidth: style.strokeWidth
  }
}
