import type { Op } from '../store.js'
import { useStore } from '../store.js'
import { translateBbox, translatePoints } from '../canvas/ink.js'
import { elementBox } from '../util/elements.js'

interface Props {
  zoom: number
}

/**
 * Eine gemeinsame gestrichelte Box um die aktuelle Auswahl — egal ob die per Rechteck-Marquee
 * (nur Elemente) oder per Lasso (Elemente + Striche) zustande kam. Ziehen bewegt alles zusammen;
 * genutzt von Stage 6 (Marquee) und Stage 7 (Lasso) gleichermaßen, statt zwei eigene Overlays zu
 * pflegen.
 */
export function SelectionOverlay({ zoom }: Props): React.ReactElement | null {
  const page = useStore((s) => s.page)
  const selection = useStore((s) => s.selection)
  const selectedStrokes = useStore((s) => s.selectedStrokes)
  const patchMany = useStore((s) => s.patchMany)
  const patchStrokes = useStore((s) => s.patchStrokes)
  const commit = useStore((s) => s.commit)

  // Einzelne Elemente zeigen ihre Auswahl schon selbst (Rahmen/Griff an TextBlock, ImageBlock,
  // TableBlock) — käme hier zusätzlich eine Box drüber, würde sie erstens doppelt und komisch
  // aussehen und zweitens als oberste, überlappende Fläche jeden weiteren Klick (z. B. zum
  // Verschieben eines Bildes) abfangen, bevor er das Element selbst erreicht. Strokes haben keine
  // eigene Auswahldarstellung, brauchen die Box also auch allein; echte Mehrfachauswahl (Marquee/
  // Lasso über mehr als ein Ziel) braucht sie für den gemeinsamen Drag.
  const isMulti = selection.length + selectedStrokes.length > 1
  if (!page || (!isMulti && !selectedStrokes.length)) return null

  const els = page.elements.filter((e) => selection.includes(e.id))
  const strokes = page.strokes.filter((s) => selectedStrokes.includes(s.id))
  if (!els.length && !strokes.length) return null

  let minX = Infinity
  let minY = Infinity
  let maxX = -Infinity
  let maxY = -Infinity

  for (const el of els) {
    const { w, h } = elementBox(el)
    minX = Math.min(minX, el.x)
    minY = Math.min(minY, el.y)
    maxX = Math.max(maxX, el.x + w)
    maxY = Math.max(maxY, el.y + h)
  }
  for (const s of strokes) {
    minX = Math.min(minX, s.bbox[0])
    minY = Math.min(minY, s.bbox[1])
    maxX = Math.max(maxX, s.bbox[2])
    maxY = Math.max(maxY, s.bbox[3])
  }

  const pad = 8
  minX -= pad
  minY -= pad
  maxX += pad
  maxY += pad

  const startDrag = (e: React.PointerEvent): void => {
    if (e.pointerType === 'pen') return
    e.stopPropagation()
    const origin = { x: e.clientX, y: e.clientY }
    const elBefore = new Map(els.map((el) => [el.id, { x: el.x, y: el.y }]))
    const strokeBefore = new Map(strokes.map((s) => [s.id, s]))
    let dx = 0
    let dy = 0

    const move = (ev: PointerEvent): void => {
      dx = (ev.clientX - origin.x) / zoom
      dy = (ev.clientY - origin.y) / zoom
      if (elBefore.size) {
        patchMany([...elBefore].map(([id, pos]) => ({ id, patch: { x: pos.x + dx, y: pos.y + dy } })))
      }
      if (strokeBefore.size) {
        patchStrokes(
          [...strokeBefore].map(([id, s]) => ({
            id,
            after: { points: translatePoints(s.points, dx, dy), bbox: translateBbox(s.bbox, dx, dy) }
          }))
        )
      }
    }
    const up = (): void => {
      window.removeEventListener('pointermove', move)
      window.removeEventListener('pointerup', up)
      if (dx === 0 && dy === 0) return
      const ops: Op[] = [
        ...[...elBefore].map(
          ([id, pos]) =>
            ({ t: 'updEl', id, before: pos, after: { x: pos.x + dx, y: pos.y + dy } }) as Op
        ),
        ...[...strokeBefore].map(
          ([id, s]) =>
            ({
              t: 'updStroke',
              id,
              before: { points: s.points, bbox: s.bbox },
              after: { points: translatePoints(s.points, dx, dy), bbox: translateBbox(s.bbox, dx, dy) }
            }) as Op
        )
      ]
      commit(ops)
    }
    window.addEventListener('pointermove', move)
    window.addEventListener('pointerup', up)
  }

  return (
    <div
      className="selection-overlay"
      style={{ left: minX, top: minY, width: maxX - minX, height: maxY - minY }}
      onPointerDown={startDrag}
    />
  )
}
