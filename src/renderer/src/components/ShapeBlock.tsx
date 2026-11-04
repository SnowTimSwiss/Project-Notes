import type { ShapeElement, ShapeKind } from '@shared/types.js'
import { useStore } from '../store.js'
import { startGroupDrag } from '../util/groupDrag.js'

interface Props {
  el: ShapeElement
  selected: boolean
  zoom: number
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
export function geometry(shape: ShapeKind, w: number, h: number, inset: number): React.ReactNode {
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
    case 'line':
      return <line x1={x0} y1={y1} x2={x1} y2={y0} />
    case 'arrow': {
      // Pfeil zeigt entlang der aufgezogenen Diagonale nach rechts oben. Gerechnet wird in
      // Bildschirmkoordinaten (y wächst nach unten) — sonst landet die Spitze woanders als
      // der Schaft, und der Pfeil sieht vorne zerbrochen aus.
      const ax = x0
      const ay = y1
      const len = Math.hypot(x1 - ax, y0 - ay) || 1
      const head = Math.min(24, len / 3)
      const ux = (x1 - ax) / len
      const uy = (y0 - ay) / len
      // Fusspunkt der Spitze und die Senkrechte dazu.
      const bx = x1 - ux * head
      const by = y0 - uy * head
      const nx = -uy * head * 0.42
      const ny = ux * head * 0.42
      return (
        <>
          <line x1={ax} y1={ay} x2={bx} y2={by} />
          <polyline points={`${bx + nx},${by + ny} ${x1},${y0} ${bx - nx},${by - ny}`} fill="none" />
        </>
      )
    }
  }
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
  strokeWidth
}: {
  shape: ShapeKind
  w: number
  h: number
  stroke: string
  fill: string | null
  strokeWidth: number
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
        {geometry(shape, w, h, strokeWidth / 2)}
      </g>
    </svg>
  )
}

export function ShapeBlock({ el, selected, zoom }: Props): React.ReactElement {
  const commit = useStore((s) => s.commit)
  const patchEl = useStore((s) => s.patchEl)
  const selection = useStore((s) => s.selection)
  const setSelection = useStore((s) => s.setSelection)

  const drag = (e: React.PointerEvent): void => {
    if (e.pointerType === 'pen' || e.button !== 0) return
    e.stopPropagation()
    if (!selection.includes(el.id)) setSelection([el.id])
    startGroupDrag(e, el.id, zoom)
  }

  const resize = (e: React.PointerEvent): void => {
    if (e.pointerType === 'pen' || e.button !== 0) return
    e.stopPropagation()
    const before = { w: el.w, h: el.h }
    const origin = { x: e.clientX, y: e.clientY }
    let latest = before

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

  const inset = el.strokeWidth / 2
  const open = el.shape === 'line' || el.shape === 'arrow'

  return (
    <div
      className={`shape-block${selected ? ' is-selected' : ''}`}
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
          {geometry(el.shape, el.w, el.h, inset)}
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
          {geometry(el.shape, el.w, el.h, inset)}
        </g>
      </svg>
      {selected && <div className="shape-resize" onPointerDown={resize} title="Größe ändern" />}
    </div>
  )
}

export function newShape(
  shape: ShapeKind,
  box: { x: number; y: number; w: number; h: number },
  z: number,
  style: { stroke: string; fill: string | null; strokeWidth: number },
  id: string
): ShapeElement {
  return {
    kind: 'shape',
    id,
    x: Math.round(box.x),
    y: Math.round(box.y),
    w: Math.max(MIN_SHAPE, Math.round(box.w)),
    h: Math.max(MIN_SHAPE, Math.round(box.h)),
    z,
    shape,
    stroke: style.stroke,
    fill: style.fill,
    strokeWidth: style.strokeWidth
  }
}
