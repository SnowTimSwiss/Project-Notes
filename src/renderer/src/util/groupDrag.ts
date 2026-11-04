import { useStore, type Op } from '../store.js'
import { translateBbox, translatePoints } from '../canvas/ink.js'

/**
 * Zieht ein Element per Maus/Finger — ist es Teil einer Mehrfachauswahl (Rahmen-Marquee), wandert
 * die ganze Gruppe gemeinsam mit, sonst nur das angefasste Element. Text-, Bild- und Tabellenblöcke
 * rufen das alle gleich auf, statt die Logik dreifach zu duplizieren.
 */
export function startGroupDrag(e: React.PointerEvent, elId: string, zoom: number): void {
  const { page, selection } = useStore.getState()
  if (!page) return
  const ids = selection.includes(elId) && selection.length > 1 ? selection : [elId]
  const before = new Map(
    page.elements.filter((el) => ids.includes(el.id)).map((el) => [el.id, { x: el.x, y: el.y }])
  )
  if (!before.size) return

  const origin = { x: e.clientX, y: e.clientY }
  let dx = 0
  let dy = 0

  const move = (ev: PointerEvent): void => {
    dx = (ev.clientX - origin.x) / zoom
    dy = (ev.clientY - origin.y) / zoom
    useStore.getState().patchMany(
      [...before].map(([id, pos]) => ({ id, patch: { x: pos.x + dx, y: pos.y + dy } }))
    )
  }
  const up = (): void => {
    window.removeEventListener('pointermove', move)
    window.removeEventListener('pointerup', up)
    if (dx === 0 && dy === 0) return
    const ops: Op[] = [...before].map(([id, pos]) => ({
      t: 'updEl',
      id,
      before: pos,
      after: { x: pos.x + dx, y: pos.y + dy }
    }))
    useStore.getState().commit(ops)
  }
  window.addEventListener('pointermove', move)
  window.addEventListener('pointerup', up)
}

/**
 * Wie startGroupDrag, aber für den direkten Griff an einen Strich (Maus, Auswahl-Werkzeug) — ist
 * der Strich Teil einer bestehenden Mehrfachauswahl aus Elementen und/oder Strichen, wandert die
 * ganze Gruppe mit, sonst nur der angefasste Strich.
 */
export function startStrokeDrag(e: React.PointerEvent, strokeId: string, zoom: number): void {
  const { page, selection, selectedStrokes } = useStore.getState()
  if (!page) return
  const groupActive = selectedStrokes.includes(strokeId) && selection.length + selectedStrokes.length > 1
  const elIds = groupActive ? selection : []
  const strokeIds = groupActive ? selectedStrokes : [strokeId]

  const elBefore = new Map(
    page.elements.filter((el) => elIds.includes(el.id)).map((el) => [el.id, { x: el.x, y: el.y }])
  )
  const strokeBefore = new Map(page.strokes.filter((s) => strokeIds.includes(s.id)).map((s) => [s.id, s]))
  if (!elBefore.size && !strokeBefore.size) return

  const origin = { x: e.clientX, y: e.clientY }
  let dx = 0
  let dy = 0

  const move = (ev: PointerEvent): void => {
    dx = (ev.clientX - origin.x) / zoom
    dy = (ev.clientY - origin.y) / zoom
    if (elBefore.size) {
      useStore
        .getState()
        .patchMany([...elBefore].map(([id, pos]) => ({ id, patch: { x: pos.x + dx, y: pos.y + dy } })))
    }
    if (strokeBefore.size) {
      useStore.getState().patchStrokes(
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
        ([id, pos]) => ({ t: 'updEl', id, before: pos, after: { x: pos.x + dx, y: pos.y + dy } }) as Op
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
    useStore.getState().commit(ops)
  }
  window.addEventListener('pointermove', move)
  window.addEventListener('pointerup', up)
}
