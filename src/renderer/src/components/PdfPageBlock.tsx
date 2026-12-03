import { useEffect, useRef, useState } from 'react'
import type { PdfPageElement } from '@shared/types.js'
import { useStore } from '../store.js'
import { startGroupDrag } from '../util/groupDrag.js'
import { acquireRenderSlot, loadPdfDoc } from '../util/pdfdoc.js'

interface Props {
  el: PdfPageElement
  sectionPath: string
  selected: boolean
}

/**
 * Gerastert wird in so vielen Gerätepixeln, wie die Seite gerade auf dem Bildschirm einnimmt —
 * gerundet nach oben auf Stufen von √2. Vorher immer mit Faktor 2: bei normaler Ansicht das
 * Vierfache an Pixeln (Zeit und Speicher), beim starken Reinzoomen trotzdem unscharf.
 * Die Stufen sorgen dafür, dass nicht jeder Zoomschritt neu rastert.
 */
const STEP = Math.SQRT2
const stepOf = (x: number): number => Math.ceil(Math.log(Math.max(x, 1e-3)) / Math.log(STEP) - 1e-9)
/** Obergrenze: ein A4-Blatt bei Faktor 4 sind gut 30 MB Bitmap. */
const MAX_SCALE = 4
const MIN_SCALE = 0.5
/** Beim Nachschärfen nach einem Zoom kurz warten, bis die Geste vorbei ist. */
const RERENDER_DELAY_MS = 180

/** Wie ImageBlock, nur dass das Bild nicht aus einer fertigen Datei kommt, sondern bei jedem
 *  Öffnen aus der Original-PDF gerastert wird — siehe pdfElements() in insert.ts. */
export function PdfPageBlock({ el, sectionPath, selected }: Props): React.ReactElement {
  const commit = useStore((s) => s.commit)
  const patchEl = useStore((s) => s.patchEl)
  const setSelection = useStore((s) => s.setSelection)
  const canvasRef = useRef<HTMLCanvasElement>(null)
  const blockRef = useRef<HTMLDivElement>(null)
  /** Liegt schon ein fertig gerastertes Bild im Canvas? (Ein frisches Canvas ist 300 px breit.) */
  const painted = useRef(false)
  const [failed, setFailed] = useState(false)
  // Gerastert wird nur, was in der Nähe des sichtbaren Bereichs liegt. Die Seiten einer langen PDF
  // stehen untereinander — der Rest wäre reine Verschwendung und blockierte beim Öffnen alles.
  const [near, setNear] = useState(false)
  // Nur die Zoom-Stufe abonnieren, nicht den Zoom selbst — sonst rendert jeder Zoomschritt neu.
  const zoomStep = useStore((s) => stepOf(s.viewport.zoom))
  const dpr = window.devicePixelRatio || 1
  const targetPx = STEP ** stepOf(el.w * STEP ** zoomStep * dpr)

  useEffect(() => {
    const node = blockRef.current
    if (!node) return
    const observer = new IntersectionObserver((entries) => setNear(entries.some((e) => e.isIntersecting)), {
      rootMargin: '900px 0px'
    })
    observer.observe(node)
    return () => observer.disconnect()
  }, [])

  useEffect(() => {
    const canvas = canvasRef.current
    if (!near) {
      // Weit weg gescrollt: Bitmap freigeben (ein A4-Blatt bei 2x sind rund 15 MB). Beim
      // Zurückkommen wird neu gerastert.
      if (canvas) {
        canvas.width = 0
        canvas.height = 0
      }
      painted.current = false
      return
    }
    let cancelled = false
    let release: (() => void) | null = null
    let task: { cancel(): void } | null = null
    setFailed(false)
    void (async () => {
      try {
        const doc = await loadPdfDoc(sectionPath, el.asset)
        const page = await doc.getPage(el.page)
        // Liegt schon ein Bild da, ist das ein Nachschärfen — erst die Geste abwarten.
        if (painted.current) {
          await new Promise((r) => setTimeout(r, RERENDER_DELAY_MS))
          if (cancelled) return
        }
        release = await acquireRenderSlot()
        if (cancelled || !canvasRef.current) return
        const natural = page.getViewport({ scale: 1 }).width
        const scale = Math.min(MAX_SCALE, Math.max(MIN_SCALE, targetPx / natural))
        const viewport = page.getViewport({ scale })
        // In eine eigene Fläche rastern und erst fertig umkopieren: sonst wäre die Seite während
        // des Nachschärfens kurz weiss.
        const off = document.createElement('canvas')
        off.width = Math.ceil(viewport.width)
        off.height = Math.ceil(viewport.height)
        const context = off.getContext('2d')
        if (!context) return
        // pdf.js zeichnet nur den bedruckten Bereich, nie den Papierhintergrund selbst — ohne
        // die weiße Füllung blieben Ränder transparent statt weiß.
        context.fillStyle = '#ffffff'
        context.fillRect(0, 0, off.width, off.height)
        const render = page.render({ canvas: off, canvasContext: context, viewport })
        task = render
        await render.promise
        const target = canvasRef.current
        if (cancelled || !target) return
        target.width = off.width
        target.height = off.height
        target.getContext('2d')?.drawImage(off, 0, 0)
        off.width = 0
        painted.current = true
      } catch {
        if (!cancelled) setFailed(true)
      } finally {
        release?.()
      }
    })()
    return () => {
      cancelled = true
      task?.cancel()
    }
  }, [sectionPath, el.asset, el.page, near, targetPx])

  const drag = (e: React.PointerEvent): void => {
    if (e.pointerType === 'pen' || e.button !== 0) return
    e.stopPropagation()
    // Ist die Seite schon Teil einer Mehrfachauswahl, bleibt die Gruppe erhalten (sonst würde
    // jeder Griff die Auswahl sofort auf sich allein zurücksetzen).
    if (!useStore.getState().selection.includes(el.id)) setSelection([el.id])
    startGroupDrag(e, el.id, useStore.getState().viewport.zoom)
  }

  const resize = (e: React.PointerEvent): void => {
    if (e.pointerType === 'pen' || e.button !== 0) return
    e.stopPropagation()
    const before = { w: el.w, h: el.h }
    const ratio = el.h / el.w
    const originX = e.clientX
    let latest = before

    const zoom = useStore.getState().viewport.zoom

    const move = (ev: PointerEvent): void => {
      const w = Math.max(60, before.w + (ev.clientX - originX) / zoom)
      latest = { w: Math.round(w), h: Math.round(w * ratio) }
      patchEl(el.id, latest)
    }
    const up = (): void => {
      window.removeEventListener('pointermove', move)
      window.removeEventListener('pointerup', up)
      if (latest.w !== before.w) commit([{ t: 'updEl', id: el.id, before, after: latest }])
    }
    window.addEventListener('pointermove', move)
    window.addEventListener('pointerup', up)
  }

  return (
    <div
      ref={blockRef}
      className={`image-block${selected ? ' is-selected' : ''}`}
      style={{ left: el.x, top: el.y, width: el.w, height: el.h, zIndex: el.z }}
      data-el-id={el.id}
      onPointerDown={drag}
    >
      {failed ? (
        <div className="pdf-block-error">PDF-Seite {el.page} konnte nicht geladen werden.</div>
      ) : (
        <canvas ref={canvasRef} className="pdf-page-canvas" />
      )}
      <div className="image-block-resize" onPointerDown={resize} title="Grösse ändern" />
    </div>
  )
}
