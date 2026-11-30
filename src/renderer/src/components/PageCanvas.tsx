import { memo, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react'
import { ulid } from 'ulid'
import type { Stroke } from '@shared/types.js'
import { useStore, type Op } from '../store.js'
import { InkLayer, type InkHandle } from './InkLayer.js'
import { TextBlock as TextBlockRaw } from './TextBlock.js'
import { ImageBlock as ImageBlockRaw } from './ImageBlock.js'
import { PdfPageBlock as PdfPageBlockRaw } from './PdfPageBlock.js'
import { TableBlock as TableBlockRaw } from './TableBlock.js'
import { MIN_SHAPE, ShapeBlock as ShapeBlockRaw, ShapePreview, newShape } from './ShapeBlock.js'
import { FileBlock as FileBlockRaw } from './FileBlock.js'
import { AudioBlock as AudioBlockRaw } from './AudioBlock.js'
import { containsPdf, filesToElements } from '../util/insert.js'
import { pointInPolygon, strokeHitsPoint, toPage, type Viewport } from '../canvas/ink.js'
import { SelectionOverlay } from './SelectionOverlay.js'
import { ContextMenu, type MenuState } from './ContextMenu.js'
import { TrashIcon } from './icons.js'
import { elementBox } from '@shared/elements.js'
import { startStrokeDrag } from '../util/groupDrag.js'
import { useAi } from '../aiStore.js'

// Jede Änderung an der Seite (Tippen, ein neuer Strich, Scrollen) rendert PageCanvas neu. Ohne
// memo bauten dabei alle Blöcke der Seite ihren Inhalt neu auf, auch die unveränderten. applyOps
// lässt unveränderte Elemente als dasselbe Objekt stehen, also reicht der flache Vergleich.
const TextBlock = memo(TextBlockRaw)
const ImageBlock = memo(ImageBlockRaw)
const PdfPageBlock = memo(PdfPageBlockRaw)
const TableBlock = memo(TableBlockRaw)
const ShapeBlock = memo(ShapeBlockRaw)
const FileBlock = memo(FileBlockRaw)
const AudioBlock = memo(AudioBlockRaw)

type Gesture =
  | { kind: 'ink' }
  | { kind: 'erase' }
  | { kind: 'pan'; last: { x: number; y: number } }
  | {
      kind: 'pinch'
      startDist: number
      startZoom: number
      startMid: { x: number; y: number }
      startTx: number
      startTy: number
    }
  // Klick auf den Hintergrund ist erst ein Textblock, wenn er OHNE Bewegung endet — bewegt sich
  // die Maus vorher über die Schwelle hinaus, wird daraus stattdessen ein Rechteck-Marquee.
  | { kind: 'clickOrMarquee'; startLocal: [number, number]; moved: boolean }
  // Freihandpfad in Seitenkoordinaten — damit stimmt er unabhängig vom Zoom mit den
  // Strich-/Element-Koordinaten überein.
  | { kind: 'lasso'; points: [number, number][] }
  // Form aufziehen: Startpunkt in Seitenkoordinaten, das Ende folgt dem Zeiger.
  | { kind: 'shape'; start: [number, number] }

interface Rect {
  x0: number
  y0: number
  x1: number
  y1: number
}

const ERASER_BUTTONS = 32
const MIN_ZOOM = 0.15
const MAX_ZOOM = 6
/** Nach einem Stiftkontakt kurz alle Finger ignorieren — Handballen soll nichts auslösen. */
const PALM_GRACE_MS = 700
/** Ab dieser Bewegung (px) wird aus dem Klick ein Marquee statt eines neuen Textblocks. */
const MARQUEE_THRESHOLD = 4
/** Fangradius (Seitenpixel bei Zoom 1) für den direkten Klick auf einen Strich mit der Maus. */
const STROKE_PICK_RADIUS = 10
/** Kachelgröße des Seitenhintergrunds in Seitenpixeln — muss zu .bg-lines/.bg-grid/.bg-dots in
 *  styles.css passen und zur Zeilenhöhe von .text-block-body, damit Text auf den Linien sitzt. */
const BG_TILE = 28

/** Liegt b vollständig innerhalb von a? Marquee wählt nur, was komplett umrandet ist — wie in Office. */
function rectContains(a: Rect, b: Rect): boolean {
  return b.x0 >= a.x0 && b.y0 >= a.y0 && b.x1 <= a.x1 && b.y1 <= a.y1
}

function clamp(n: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, n))
}

function pressureOf(e: PointerEvent | React.PointerEvent): number {
  return e.pressure > 0 ? e.pressure : 0.5
}

export function PageCanvas(): React.ReactElement {
  const page = useStore((s) => s.page)
  const viewport = useStore((s) => s.viewport)
  const tool = useStore((s) => s.tool)
  const penColor = useStore((s) => s.penColor)
  const penSize = useStore((s) => s.penSize)
  const highlighterColor = useStore((s) => s.highlighterColor)
  const selection = useStore((s) => s.selection)
  const selectedStrokes = useStore((s) => s.selectedStrokes)
  const editingId = useStore((s) => s.editingId)
  const shapeKind = useStore((s) => s.shapeKind)
  const shapeStroke = useStore((s) => s.shapeStroke)
  const shapeFill = useStore((s) => s.shapeFill)
  const shapeWidth = useStore((s) => s.shapeWidth)
  const setTool = useStore((s) => s.setTool)
  const removeSelected = useStore((s) => s.removeSelected)
  const duplicateSelected = useStore((s) => s.duplicateSelected)
  const raiseSelected = useStore((s) => s.raiseSelected)
  const selectAll = useStore((s) => s.selectAll)

  const setViewport = useStore((s) => s.setViewport)
  const setSelection = useStore((s) => s.setSelection)
  const setSelectedStrokes = useStore((s) => s.setSelectedStrokes)
  const addTextAt = useStore((s) => s.addTextAt)
  const commit = useStore((s) => s.commit)
  const applySilently = useStore((s) => s.applySilently)
  const addElements = useStore((s) => s.addElements)
  const sectionPath = useStore((s) => s.sectionPath())
  const topZ = useStore((s) => s.topZ)
  const promptImport = useStore((s) => s.promptImport)

  const stage = useRef<HTMLDivElement>(null)
  const ink = useRef<InkHandle>(null)
  const gesture = useRef<Gesture | null>(null)
  const erased = useRef<Stroke[]>([])
  const touches = useRef(new Map<number, { x: number; y: number }>())
  const penActiveUntil = useRef(0)
  const [marquee, setMarquee] = useState<Rect | null>(null)
  const [lassoPath, setLassoPath] = useState<[number, number][] | null>(null)
  const [shapeDraft, setShapeDraft] = useState<Rect | null>(null)
  const [menu, setMenu] = useState<MenuState | null>(null)
  const spaceDown = useRef(false)

  useEffect(() => {
    const down = (e: KeyboardEvent): void => {
      if (e.code === 'Space' && !(e.target as HTMLElement)?.isContentEditable) spaceDown.current = true
    }
    const up = (e: KeyboardEvent): void => {
      if (e.code === 'Space') spaceDown.current = false
    }
    window.addEventListener('keydown', down)
    window.addEventListener('keyup', up)
    return () => {
      window.removeEventListener('keydown', down)
      window.removeEventListener('keyup', up)
    }
  }, [])

  // Größe des sichtbaren Ausschnitts in Bildschirmpixeln — für die Bildlaufleisten, die zeigen,
  // wie weit der Inhalt (z.B. ein hoch gestapeltes PDF) über den Ausschnitt hinausreicht.
  const [stageSize, setStageSize] = useState({ w: 0, h: 0 })
  useLayoutEffect(() => {
    const el = stage.current
    if (!el) return
    const update = (): void => setStageSize({ w: el.clientWidth, h: el.clientHeight })
    update()
    const ro = new ResizeObserver(update)
    ro.observe(el)
    return () => ro.disconnect()
  }, [])

  // overflow:hidden verhindert nur Bildlaufleisten, nicht das Scrollen selbst: läuft der
  // Cursor beim Tippen über den Rand, scrollt der Browser die Stage, um ihn sichtbar zu halten.
  // Dann rutschen Raster und Bildlaufleisten mit weg, obwohl der Viewport gleich bleibt. Den
  // Versatz deshalb sofort in ein Verschieben des Viewports umrechnen und zurücksetzen — so
  // folgt die Ansicht dem Cursor, und alles bleibt an seinem Platz.
  useLayoutEffect(() => {
    const el = stage.current
    if (!el) return
    const onScroll = (): void => {
      const dx = el.scrollLeft
      const dy = el.scrollTop
      if (!dx && !dy) return
      el.scrollLeft = 0
      el.scrollTop = 0
      const { viewport: vp, setViewport: set } = useStore.getState()
      set({ ...vp, tx: vp.tx - dx, ty: vp.ty - dy })
    }
    el.addEventListener('scroll', onScroll)
    return () => el.removeEventListener('scroll', onScroll)
  }, [])

  const bounds = useMemo(() => {
    let w = 1400
    let h = 2000
    for (const el of page?.elements ?? []) {
      const box = elementBox(el)
      w = Math.max(w, el.x + box.w + 600)
      h = Math.max(h, el.y + box.h + 600)
    }
    for (const s of page?.strokes ?? []) {
      w = Math.max(w, s.bbox[2] + 600)
      h = Math.max(h, s.bbox[3] + 600)
    }
    return { w, h }
  }, [page])

  if (!page) return <div className="stage stage-empty">Keine Seite geöffnet</div>

  const localXY = (e: { clientX: number; clientY: number }): [number, number] => {
    const rect = stage.current!.getBoundingClientRect()
    return [e.clientX - rect.left, e.clientY - rect.top]
  }

  const pagePoint = (e: { clientX: number; clientY: number }): [number, number] => {
    const [lx, ly] = localXY(e)
    return toPage(viewport, lx, ly)
  }

  const zoomAt = (factor: number, lx: number, ly: number): void => {
    const zoom = clamp(viewport.zoom * factor, MIN_ZOOM, MAX_ZOOM)
    const k = zoom / viewport.zoom
    setViewport({
      zoom,
      tx: lx - (lx - viewport.tx) * k,
      ty: ly - (ly - viewport.ty) * k
    })
  }

  const startInk = (e: React.PointerEvent): void => {
    const [px, py] = pagePoint(e)
    const highlighter = tool === 'highlighter'
    ink.current?.begin(
      { x: px, y: py, p: pressureOf(e) },
      {
        tool: highlighter ? 'highlighter' : 'pen',
        color: highlighter ? highlighterColor : penColor,
        size: highlighter ? penSize * 5.5 : penSize
      }
    )
    gesture.current = { kind: 'ink' }
  }

  const eraseAt = (px: number, py: number): void => {
    const radius = 11 / viewport.zoom
    const hits = (page.strokes ?? []).filter((s) => strokeHitsPoint(s, px, py, radius))
    if (!hits.length) return
    erased.current.push(...hits)
    applySilently(hits.map((stroke) => ({ t: 'delStroke', stroke }) as Op))
  }

  const finishGesture = (e: React.PointerEvent): void => {
    const g = gesture.current
    gesture.current = null

    if (g?.kind === 'ink') {
      const result = ink.current?.finish()
      if (result) commit([{ t: 'addStroke', stroke: { ...result.stroke, id: ulid() } }])
    }
    if (g?.kind === 'erase' && erased.current.length) {
      commit(erased.current.map((stroke) => ({ t: 'delStroke', stroke }) as Op))
      erased.current = []
    }
    if (g?.kind === 'clickOrMarquee') {
      if (!g.moved) {
        // Reine Klick-Geste ohne Bewegung: wie gehabt ein neuer Textblock.
        setSelection([])
        const [px, py] = pagePoint(e)
        addTextAt(px, py - 14)
      }
      setMarquee(null)
    }
    if (g?.kind === 'shape') {
      const [px, py] = pagePoint(e)
      const [sx, sy] = g.start
      // Ein reiner Klick ohne Ziehen setzt eine Form in Standardgröße — wie in Office.
      const box =
        Math.abs(px - sx) < MIN_SHAPE && Math.abs(py - sy) < MIN_SHAPE
          ? { x: sx, y: sy, w: 220, h: 140 }
          : { x: Math.min(sx, px), y: Math.min(sy, py), w: Math.abs(px - sx), h: Math.abs(py - sy) }
      addElements([
        newShape(
          shapeKind,
          box,
          topZ(),
          { stroke: shapeStroke, fill: shapeFill, strokeWidth: shapeWidth },
          ulid(),
          { flipX: px < sx, flipY: py > sy }
        )
      ])
      setShapeDraft(null)
      // Nach dem Zeichnen zurück zum Zeiger — sonst zieht der nächste Klick versehentlich die
      // nächste Form auf, statt die gerade gesetzte anzufassen.
      setTool('select')
    }
    if (g?.kind === 'lasso') {
      if (g.points.length > 2 && page) {
        const strokeIds = page.strokes
          .filter((s) => {
            for (let i = 0; i < s.points.length; i += 3) {
              if (pointInPolygon(s.points[i], s.points[i + 1], g.points)) return true
            }
            return false
          })
          .map((s) => s.id)

        const elIds = page.elements
          .filter((el) => {
            const box = elementBox(el)
            return pointInPolygon(el.x + box.w / 2, el.y + box.h / 2, g.points)
          })
          .map((el) => el.id)

        setSelection(elIds)
        setSelectedStrokes(strokeIds)
      }
      setLassoPath(null)
    }
  }

  // Welches Gerät zuletzt über der Fläche war: schwebt der Stift, zeigt er nur den Punkt statt des
  // Mauszeigers (auch über Textblöcken & Co.); sobald die Maus sich bewegt, ist der Zeiger zurück.
  // Berührung bleibt aussen vor — sie hat gar keinen Zeiger, der umschalten müsste.
  const setPenInput = (e: React.PointerEvent): void => {
    if (e.pointerType === 'touch') return
    stage.current?.classList.toggle('pen-input', e.pointerType === 'pen')
  }

  const onPointerDownCapture = (e: React.PointerEvent): void => {
    // Die Auswahlbox (verschieben, Größe ändern) bekommt alle Eingaben selbst — auch vom Stift —,
    // sonst finge das aktive Werkzeug (z. B. Lasso) den Griff ab und zöge eine neue Auswahl auf.
    if ((e.target as HTMLElement).closest?.('.selection-overlay')) return
    const now = Date.now()
    setPenInput(e)

    if (e.pointerType === 'pen') {
      penActiveUntil.current = now + PALM_GRACE_MS
      e.preventDefault()
      e.stopPropagation()
      stage.current?.setPointerCapture(e.pointerId)
      const [px, py] = pagePoint(e)
      if (tool === 'eraser' || (e.buttons & ERASER_BUTTONS) !== 0) {
        gesture.current = { kind: 'erase' }
        eraseAt(px, py)
      } else if (tool === 'shape') {
        gesture.current = { kind: 'shape', start: [px, py] }
        setShapeDraft({ x0: px, y0: py, x1: px, y1: py })
      } else if (tool === 'lasso') {
        gesture.current = { kind: 'lasso', points: [[px, py]] }
        setLassoPath([[px, py]])
      } else {
        startInk(e)
      }
      return
    }

    if (e.pointerType === 'touch') {
      e.preventDefault()
      e.stopPropagation()
      if (now < penActiveUntil.current) return
      touches.current.set(e.pointerId, { x: e.clientX, y: e.clientY })
      stage.current?.setPointerCapture(e.pointerId)

      if (touches.current.size === 1) {
        gesture.current = { kind: 'pan', last: { x: e.clientX, y: e.clientY } }
      } else if (touches.current.size === 2) {
        const [a, b] = [...touches.current.values()]
        const rect = stage.current!.getBoundingClientRect()
        gesture.current = {
          kind: 'pinch',
          startDist: Math.hypot(a.x - b.x, a.y - b.y) || 1,
          startZoom: viewport.zoom,
          startMid: { x: (a.x + b.x) / 2 - rect.left, y: (a.y + b.y) / 2 - rect.top },
          startTx: viewport.tx,
          startTy: viewport.ty
        }
      }
      return
    }

    // Maus / Trackpad
    if (e.button === 1 || (e.button === 0 && spaceDown.current)) {
      e.preventDefault()
      e.stopPropagation()
      stage.current?.setPointerCapture(e.pointerId)
      gesture.current = { kind: 'pan', last: { x: e.clientX, y: e.clientY } }
      return
    }
    if (e.button !== 0) return

    if (tool === 'pen' || tool === 'highlighter') {
      e.preventDefault()
      e.stopPropagation()
      stage.current?.setPointerCapture(e.pointerId)
      startInk(e)
      return
    }
    if (tool === 'eraser') {
      e.preventDefault()
      e.stopPropagation()
      stage.current?.setPointerCapture(e.pointerId)
      gesture.current = { kind: 'erase' }
      const [px, py] = pagePoint(e)
      eraseAt(px, py)
      return
    }
    if (tool === 'lasso') {
      e.preventDefault()
      e.stopPropagation()
      stage.current?.setPointerCapture(e.pointerId)
      const [px, py] = pagePoint(e)
      gesture.current = { kind: 'lasso', points: [[px, py]] }
      setLassoPath([[px, py]])
      return
    }
    if (tool === 'shape') {
      e.preventDefault()
      e.stopPropagation()
      stage.current?.setPointerCapture(e.pointerId)
      const [px, py] = pagePoint(e)
      gesture.current = { kind: 'shape', start: [px, py] }
      setShapeDraft({ x0: px, y0: py, x1: px, y1: py })
      return
    }

    // Klick auf den freien Hintergrund: Cursor setzen und lostippen — der OneNote-Kern.
    if ((e.target as HTMLElement).dataset.background === 'true') {
      // Striche haben kein eigenes DOM-Element zum Anklicken (sie leben auf dem Ink-Canvas
      // darunter, das pointer-events:none hat) — also hier per Hand testen, ob der Klick einen
      // trifft, bevor er als Hintergrundklick (→ Textblock/Marquee) durchgeht.
      const [px, py] = pagePoint(e)
      const radius = STROKE_PICK_RADIUS / viewport.zoom
      const hitStroke = [...page.strokes].reverse().find((s) => strokeHitsPoint(s, px, py, radius))

      if (hitStroke) {
        e.preventDefault()
        stage.current?.setPointerCapture(e.pointerId)
        if (!selectedStrokes.includes(hitStroke.id)) {
          setSelection([])
          setSelectedStrokes([hitStroke.id])
        }
        startStrokeDrag(e, hitStroke.id, viewport.zoom)
        return
      }

      // Ohne preventDefault zieht die Standardaktion des Mousedown den Fokus wieder auf die
      // Seite, der frische Block gilt als leer und löscht sich sofort selbst.
      e.preventDefault()

      // Erst beim Loslassen entscheidet sich, ob das ein Klick (→ Textblock) oder eine
      // Bewegung (→ Rechteck-Marquee für Mehrfachauswahl) war. Alle anderen Werkzeuge sind
      // oben schon abgebogen, hier ist also immer der Zeiger aktiv.
      stage.current?.setPointerCapture(e.pointerId)
      gesture.current = { kind: 'clickOrMarquee', startLocal: localXY(e), moved: false }
    }
  }

  const onPointerMoveCapture = (e: React.PointerEvent): void => {
    setPenInput(e)
    const g = gesture.current
    if (!g) return
    e.preventDefault()
    e.stopPropagation()

    if (g.kind === 'ink') {
      const native = e.nativeEvent
      const batch = native.getCoalescedEvents?.() ?? []
      for (const ev of batch.length ? batch : [native]) {
        const [px, py] = pagePoint(ev)
        ink.current?.extend({ x: px, y: py, p: pressureOf(ev) })
      }
      return
    }

    if (g.kind === 'erase') {
      const [px, py] = pagePoint(e)
      eraseAt(px, py)
      return
    }

    if (g.kind === 'lasso') {
      const [px, py] = pagePoint(e)
      g.points.push([px, py])
      setLassoPath([...g.points])
      return
    }

    if (g.kind === 'shape') {
      const [px, py] = pagePoint(e)
      setShapeDraft({ x0: g.start[0], y0: g.start[1], x1: px, y1: py })
      return
    }

    if (g.kind === 'pan') {
      if (e.pointerType === 'touch') touches.current.set(e.pointerId, { x: e.clientX, y: e.clientY })
      setViewport({
        ...viewport,
        tx: viewport.tx + (e.clientX - g.last.x),
        ty: viewport.ty + (e.clientY - g.last.y)
      })
      g.last = { x: e.clientX, y: e.clientY }
      return
    }

    if (g.kind === 'clickOrMarquee') {
      const [lx, ly] = localXY(e)
      const [sx, sy] = g.startLocal
      if (!g.moved && Math.hypot(lx - sx, ly - sy) < MARQUEE_THRESHOLD) return
      g.moved = true

      const rect: Rect = { x0: Math.min(sx, lx), y0: Math.min(sy, ly), x1: Math.max(sx, lx), y1: Math.max(sy, ly) }
      setMarquee(rect)

      const stageRect = stage.current!.getBoundingClientRect()
      const ids: string[] = []
      stage.current?.querySelectorAll<HTMLElement>('[data-el-id]').forEach((node) => {
        const r = node.getBoundingClientRect()
        const box: Rect = {
          x0: r.left - stageRect.left,
          y0: r.top - stageRect.top,
          x1: r.right - stageRect.left,
          y1: r.bottom - stageRect.top
        }
        if (rectContains(rect, box)) ids.push(node.dataset.elId as string)
      })
      setSelection(ids)

      // Striche liegen in Seitenkoordinaten, nicht in Bildschirmpixeln der Stage — das Marquee
      // dafür erst durch die Viewport-Transformation schicken.
      const [px0, py0] = toPage(viewport, rect.x0, rect.y0)
      const [px1, py1] = toPage(viewport, rect.x1, rect.y1)
      const pageRect: Rect = { x0: px0, y0: py0, x1: px1, y1: py1 }
      setSelectedStrokes(
        page.strokes
          .filter((s) => rectContains(pageRect, { x0: s.bbox[0], y0: s.bbox[1], x1: s.bbox[2], y1: s.bbox[3] }))
          .map((s) => s.id)
      )
      return
    }

    if (g.kind === 'pinch') {
      touches.current.set(e.pointerId, { x: e.clientX, y: e.clientY })
      if (touches.current.size < 2) return
      const [a, b] = [...touches.current.values()]
      const rect = stage.current!.getBoundingClientRect()
      const dist = Math.hypot(a.x - b.x, a.y - b.y) || 1
      const mid = { x: (a.x + b.x) / 2 - rect.left, y: (a.y + b.y) / 2 - rect.top }
      const zoom = clamp((dist / g.startDist) * g.startZoom, MIN_ZOOM, MAX_ZOOM)
      const anchorX = (g.startMid.x - g.startTx) / g.startZoom
      const anchorY = (g.startMid.y - g.startTy) / g.startZoom
      setViewport({ zoom, tx: mid.x - anchorX * zoom, ty: mid.y - anchorY * zoom })
    }
  }

  const onPointerUpCapture = (e: React.PointerEvent): void => {
    if (e.pointerType === 'touch') touches.current.delete(e.pointerId)
    if (e.pointerType === 'pen') penActiveUntil.current = Date.now() + PALM_GRACE_MS
    if (gesture.current) {
      e.preventDefault()
      e.stopPropagation()
    }
    finishGesture(e)
  }

  const onPointerCancelCapture = (e: React.PointerEvent): void => {
    if (e.pointerType === 'touch') touches.current.delete(e.pointerId)
    ink.current?.cancel()
    gesture.current = null
    erased.current = []
    setMarquee(null)
    setLassoPath(null)
    setShapeDraft(null)
  }

  const onWheel = (e: React.WheelEvent): void => {
    e.preventDefault()
    const [lx, ly] = localXY(e)
    if (e.ctrlKey) {
      zoomAt(Math.exp(-e.deltaY * 0.0016), lx, ly)
      return
    }
    setViewport({ ...viewport, tx: viewport.tx - e.deltaX, ty: viewport.ty - e.deltaY })
  }

  const onDrop = async (e: React.DragEvent): Promise<void> => {
    e.preventDefault()
    const files = [...e.dataTransfer.files]
    if (!files.length || !sectionPath) return
    const [px, py] = pagePoint(e)
    if (containsPdf(files)) {
      promptImport(files, sectionPath, { x: px, y: py }, topZ())
      return
    }
    addElements(await filesToElements(files, sectionPath, { x: px, y: py }, topZ()))
  }

  /** Rechtsklick auf der Seite: was hier steht, bezieht sich immer auf das, was darunter liegt. */
  const onContextMenu = (e: React.MouseEvent): void => {
    e.preventDefault()
    const hit = (e.target as HTMLElement).closest<HTMLElement>('[data-el-id]')
    const id = hit?.dataset.elId ?? null
    // Auf ein Element ausserhalb der aktuellen Auswahl zu zielen wählt es zuerst aus — sonst
    // würde „Löschen“ etwas anderes treffen als das, worauf man geklickt hat.
    if (id && !selection.includes(id)) {
      setSelection([id])
      setSelectedStrokes([])
    }
    // Rechtsklick auf den leeren Hintergrund meint den Hintergrund — nicht die Auswahl, die
    // gerade zufällig noch besteht. Strich-Auswahlen haben kein Element unter dem Zeiger,
    // dafür ihre gemeinsame Auswahlbox.
    const onSelectionBox = !!(e.target as HTMLElement).closest('.selection-overlay')
    const hasTarget = !!id || onSelectionBox
    if (!hasTarget) {
      setSelection([])
      setSelectedStrokes([])
    }

    setMenu({
      x: e.clientX,
      y: e.clientY,
      entries: hasTarget
        ? [
            // Die Auswahl geht bei jeder Frage ohnehin als Kontext mit („das hier").
            { kind: 'item', label: 'Assistent fragen …', onSelect: () => useAi.getState().compose('Zur Auswahl: ') },
            ...(useStore.getState().selectedStrokes.length
              ? [
                  {
                    kind: 'item' as const,
                    label: 'Handschrift in Text umwandeln',
                    onSelect: () =>
                      useAi
                        .getState()
                        .quick('Wandle die ausgewählte Handschrift in getippten Text um und stell ihn daneben.')
                  }
                ]
              : []),
            { kind: 'sep' },
            { kind: 'item', label: 'Duplizieren (Strg+D)', onSelect: () => duplicateSelected() },
            { kind: 'item', label: 'In den Vordergrund', onSelect: () => raiseSelected(true) },
            { kind: 'item', label: 'In den Hintergrund', onSelect: () => raiseSelected(false) },
            { kind: 'sep' },
            {
              kind: 'item',
              label: 'Löschen',
              icon: <TrashIcon size={14} />,
              danger: true,
              onSelect: () => removeSelected()
            }
          ]
        : [
            {
              kind: 'item',
              label: 'Hier schreiben',
              onSelect: () => {
                const [px, py] = pagePoint(e)
                addTextAt(px, py - 14)
              }
            },
            {
              kind: 'item',
              label: 'Alles auswählen',
              onSelect: () => {
                selectAll()
              }
            }
          ]
    })
  }

  // Beim Schreiben ersetzt ein kleiner Punkt (--dot-cursor, siehe styles.css) den Mauszeiger.
  // Mit einem physischen Stift gilt das unabhängig vom Werkzeug — er schreibt ja immer —, das
  // erledigt die Klasse .pen-input (setPenInput).
  const cursor =
    tool === 'pen' || tool === 'highlighter'
      ? 'var(--dot-cursor)'
      : tool === 'lasso' || tool === 'shape'
      ? 'crosshair'
      : tool === 'eraser'
        ? 'cell'
        : 'text'

  const stageStyle: React.CSSProperties = { cursor }

  // Bei einem unendlichen Canvas gibt es keine native Bildlaufleiste — ohne Feedback merkt man
  // nicht, wie weit z.B. ein mehrseitig gestapeltes PDF nach unten reicht. Position/Größe der
  // Balken spiegeln einfach das Verhältnis von bounds (Inhalt) zum sichtbaren Ausschnitt.
  const viewW = stageSize.w / viewport.zoom
  const viewH = stageSize.h / viewport.zoom
  const scrollX = -viewport.tx / viewport.zoom
  const scrollY = -viewport.ty / viewport.zoom

  // Das Raster lebt auf einem eigenen Backdrop statt auf einem begrenzten "Blatt" — dadurch
  // wirkt der Canvas wie bei OneNote unendlich in jede Richtung, statt an einer sichtbaren
  // Kante mit Schlagschatten aufzuhören. Er bekommt exakt denselben transform-String wie
  // .page-content statt Position/Größe des CSS-Musters separat aus dem Viewport nachzurechnen —
  // sonst rundet der Browser Backdrop und Seiteninhalt beim Skalieren unterschiedlich: die
  // Linien werden beim Rauszoomen subpixelbreit und verschwinden, und beim Reinzoomen driftet
  // das Muster sichtbar gegen den Seiteninhalt.
  const pageTransform = `translate(${viewport.tx}px, ${viewport.ty}px) scale(${viewport.zoom})`
  // Großzügig über den sichtbaren Ausschnitt hinaus, damit beim Pannen (das erst im nächsten
  // Render nachzieht) keine Lücke am Rand aufblitzt.
  // Der Zuschlag ist in Bildschirmpixeln gedacht (deshalb /zoom) — beim Rauszoomen deckt derselbe
  // Seiten-Zuschlag sonst kaum noch sichtbare Fläche ab und am Rand blitzt eine Lücke auf.
  const gridPad = 112 / viewport.zoom
  // Der Backdrop wandert mit dem Ausschnitt mit, aber in SEITEN-Koordinaten: die Verschiebung
  // gehört deshalb hinter scale() in denselben transform und nicht in left/top — left/top wären
  // unskalierte Stage-Pixel, wodurch das Muster bei jedem Zoom ≠ 1 um gridLeft*(zoom-1) gegen
  // den Seiteninhalt verrutscht.
  // Auf ganze Kacheln gerundet, weil das CSS-Muster an der Ecke des Backdrops beginnt: ohne das
  // Runden wandert seine Phase beim Pannen mit und die Linien driften unter dem Text weg.
  const gridLeft = Math.floor((scrollX - gridPad) / BG_TILE) * BG_TILE
  const gridTop = Math.floor((scrollY - gridPad) / BG_TILE) * BG_TILE
  const gridW = Math.ceil((scrollX + viewW + gridPad - gridLeft) / BG_TILE) * BG_TILE
  const gridH = Math.ceil((scrollY + viewH + gridPad - gridTop) / BG_TILE) * BG_TILE
  const gridTransform = `${pageTransform} translate(${gridLeft}px, ${gridTop}px)`

  const totalW = Math.max(bounds.w, viewW)
  const totalH = Math.max(bounds.h, viewH)
  const showVScroll = stageSize.h > 0 && totalH > viewH + 1
  const showHScroll = stageSize.w > 0 && totalW > viewW + 1
  const vFrac = clamp(viewH / totalH, 0.04, 1)
  const hFrac = clamp(viewW / totalW, 0.04, 1)
  const vPos = totalH > viewH ? clamp(scrollY / (totalH - viewH), 0, 1) : 0
  const hPos = totalW > viewW ? clamp(scrollX / (totalW - viewW), 0, 1) : 0

  const dragVThumb = (e: React.PointerEvent): void => {
    if (e.button !== 0) return
    e.stopPropagation()
    const trackLen = (e.currentTarget.parentElement as HTMLElement).getBoundingClientRect().height
    const startY = e.clientY
    const startTy = viewport.ty
    const move = (ev: PointerEvent): void => {
      const deltaPage = ((ev.clientY - startY) / trackLen) * totalH
      setViewport({ ...viewport, ty: startTy - deltaPage * viewport.zoom })
    }
    const up = (): void => {
      window.removeEventListener('pointermove', move)
      window.removeEventListener('pointerup', up)
    }
    window.addEventListener('pointermove', move)
    window.addEventListener('pointerup', up)
  }

  const dragHThumb = (e: React.PointerEvent): void => {
    if (e.button !== 0) return
    e.stopPropagation()
    const trackLen = (e.currentTarget.parentElement as HTMLElement).getBoundingClientRect().width
    const startX = e.clientX
    const startTx = viewport.tx
    const move = (ev: PointerEvent): void => {
      const deltaPage = ((ev.clientX - startX) / trackLen) * totalW
      setViewport({ ...viewport, tx: startTx - deltaPage * viewport.zoom })
    }
    const up = (): void => {
      window.removeEventListener('pointermove', move)
      window.removeEventListener('pointerup', up)
    }
    window.addEventListener('pointermove', move)
    window.addEventListener('pointerup', up)
  }

  return (
    <div
      ref={stage}
      className="stage"
      data-background="true"
      style={stageStyle}
      onPointerDownCapture={onPointerDownCapture}
      onPointerMoveCapture={onPointerMoveCapture}
      onPointerUpCapture={onPointerUpCapture}
      onPointerCancelCapture={onPointerCancelCapture}
      onWheel={onWheel}
      onDragOver={(e) => e.preventDefault()}
      onDrop={(e) => void onDrop(e)}
      onContextMenu={onContextMenu}
    >
      <div
        className={`grid-backdrop bg-${page.background}`}
        style={{
          width: gridW,
          height: gridH,
          transform: gridTransform
        }}
      />
      <div
        className="page-content"
        data-background="true"
        style={{
          width: bounds.w,
          height: bounds.h,
          transform: pageTransform
        }}
      >
        {page.elements.map((el) => {
          if (el.kind === 'text') {
            return (
              <TextBlock
                key={el.id}
                el={el}
                selected={selection.includes(el.id)}
                editing={editingId === el.id}
              />
            )
          }
          if (el.kind === 'image') {
            return sectionPath ? (
              <ImageBlock
                key={el.id}
                el={el}
                sectionPath={sectionPath}
                selected={selection.includes(el.id)}
              />
            ) : null
          }
          if (el.kind === 'pdf') {
            return sectionPath ? (
              <PdfPageBlock
                key={el.id}
                el={el}
                sectionPath={sectionPath}
                selected={selection.includes(el.id)}
              />
            ) : null
          }
          if (el.kind === 'file') {
            return sectionPath ? (
              <FileBlock
                key={el.id}
                el={el}
                sectionPath={sectionPath}
                selected={selection.includes(el.id)}
              />
            ) : null
          }
          if (el.kind === 'audio') {
            return sectionPath ? (
              <AudioBlock
                key={el.id}
                el={el}
                sectionPath={sectionPath}
                selected={selection.includes(el.id)}
              />
            ) : null
          }
          if (el.kind === 'shape') {
            return <ShapeBlock key={el.id} el={el} selected={selection.includes(el.id)} />
          }
          return <TableBlock key={el.id} el={el} selected={selection.includes(el.id)} />
        })}
        <SelectionOverlay zoom={viewport.zoom} />
        {shapeDraft && (
          <div
            className="shape-draft"
            style={{
              left: Math.min(shapeDraft.x0, shapeDraft.x1),
              top: Math.min(shapeDraft.y0, shapeDraft.y1),
              width: Math.abs(shapeDraft.x1 - shapeDraft.x0),
              height: Math.abs(shapeDraft.y1 - shapeDraft.y0)
            }}
          >
            {/* Nicht nur ein gestricheltes Rechteck: schon beim Aufziehen steht die Form
                in Farbe, Füllung und Strichstärke da, die sie nachher hat. */}
            <ShapePreview
              shape={shapeKind}
              w={Math.abs(shapeDraft.x1 - shapeDraft.x0)}
              h={Math.abs(shapeDraft.y1 - shapeDraft.y0)}
              stroke={shapeStroke}
              fill={shapeFill}
              strokeWidth={shapeWidth}
              flipX={shapeDraft.x1 < shapeDraft.x0}
              flipY={shapeDraft.y1 > shapeDraft.y0}
            />
          </div>
        )}
        {lassoPath && lassoPath.length > 1 && (
          <svg className="lasso-path" width={bounds.w} height={bounds.h}>
            <polyline points={lassoPath.map(([x, y]) => `${x},${y}`).join(' ')} />
          </svg>
        )}
      </div>
      <InkLayer ref={ink} strokes={page.strokes} viewport={viewport as Viewport} />
      {showVScroll && (
        <div className="canvas-scrollbar canvas-scrollbar-v">
          <div
            className="canvas-scrollbar-thumb"
            style={{ height: `${vFrac * 100}%`, top: `${vPos * (1 - vFrac) * 100}%` }}
            onPointerDown={dragVThumb}
          />
        </div>
      )}
      {showHScroll && (
        <div className="canvas-scrollbar canvas-scrollbar-h">
          <div
            className="canvas-scrollbar-thumb"
            style={{ width: `${hFrac * 100}%`, left: `${hPos * (1 - hFrac) * 100}%` }}
            onPointerDown={dragHThumb}
          />
        </div>
      )}
      {menu && <ContextMenu state={menu} onClose={() => setMenu(null)} />}
      {marquee && (
        <div
          className="marquee-rect"
          style={{
            left: marquee.x0,
            top: marquee.y0,
            width: marquee.x1 - marquee.x0,
            height: marquee.y1 - marquee.y0
          }}
        />
      )}
    </div>
  )
}
