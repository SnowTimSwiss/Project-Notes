import { useStore, type Op } from '../store.js'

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
