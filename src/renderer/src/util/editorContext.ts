import { pageHandles } from '@shared/digest.js'
import { elementBox } from '@shared/elements.js'
import { useStore } from '../store.js'

/**
 * Was der Benutzer in diesem Augenblick vor sich hat.
 *
 * Wird an zwei Stellen gebraucht: als Werkzeug (read_context) und, wichtiger, bei *jeder* Frage,
 * die aus dem Panel hinausgeht. Denn „was ist das hier?" und „und jetzt?" sind nur beantwortbar,
 * wenn der sichtbare Ausschnitt und die Auswahl schon in der Frage mitkommen — sonst muss das
 * Modell erst raten, dass es nachsehen sollte.
 */
export interface EditorContext {
  file: string | null
  title: string | null
  tool: string
  zoom: number
  /** Sichtbarer Bereich in Seitenkoordinaten, direkt als view_page-region verwendbar. */
  visible: [number, number, number, number] | null
  /**
   * Kürzel dessen, was im sichtbaren Bereich liegt. Damit muss das Modell nicht aus Koordinaten
   * erschliessen, ob „die Skizze" gerade zu sehen ist — die häufigste Stelle, an der es sonst
   * einfach behauptet, sie sei noch da.
   */
  visibleHandles: string[]
  /** Wie viel auf der Seite ausserhalb des Ausschnitts liegt. */
  hidden: number
  /** Ausgewählte Elemente als Kürzel. */
  selection: string[]
  selectedStrokes: number
  /** Tintenblöcke, zu denen ausgewählte Striche gehören — „wandle das hier in Text um". */
  selectedInk: string[]
  editing: string | null
}

export function editorContext(): EditorContext {
  const state = useStore.getState()
  const stage = document.querySelector('.stage')?.getBoundingClientRect()
  const { tx, ty, zoom } = state.viewport

  // Die Fläche trägt translate(tx,ty) scale(zoom) — der sichtbare Kasten ist also die Bühne,
  // zurückgerechnet in Seitenkoordinaten.
  const visible: [number, number, number, number] | null = stage
    ? [
        Math.round(-tx / zoom),
        Math.round(-ty / zoom),
        Math.round((-tx + stage.width) / zoom),
        Math.round((-ty + stage.height) / zoom)
      ]
    : null

  const handles = state.page ? pageHandles(state.page) : null

  const overlaps = (box: [number, number, number, number]): boolean =>
    !visible || (box[0] < visible[2] && box[2] > visible[0] && box[1] < visible[3] && box[3] > visible[1])

  const visibleHandles: string[] = []
  let hidden = 0
  for (const [handle, el] of handles?.elements ?? []) {
    const size = elementBox(el)
    if (overlaps([el.x, el.y, el.x + size.w, el.y + size.h])) visibleHandles.push(handle)
    else hidden++
  }
  for (const [handle, block] of handles?.ink ?? []) {
    if (overlaps(block.bbox)) visibleHandles.push(handle)
    else hidden++
  }

  return {
    file: state.currentFile ?? null,
    title: state.page?.title ?? null,
    tool: state.tool,
    zoom,
    visible,
    visibleHandles,
    hidden,
    selection: state.selection.map((id) => handles?.handleOf.get(id) ?? id),
    selectedStrokes: state.selectedStrokes.length,
    selectedInk: [...(handles?.ink ?? [])]
      .filter(([, block]) => block.strokeIds.some((id) => state.selectedStrokes.includes(id)))
      .map(([handle]) => handle),
    editing: state.editingId ? (handles?.handleOf.get(state.editingId) ?? null) : null
  }
}
