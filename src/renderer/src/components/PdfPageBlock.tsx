import { useEffect, useRef, useState } from 'react'
import type { PdfPageElement } from '@shared/types.js'
import { useStore } from '../store.js'
import { startGroupDrag } from '../util/groupDrag.js'
import { acquireRenderSlot, loadPdfDoc } from '../util/pdfdoc.js'

interface Props {
  el: PdfPageElement
  sectionPath: string
  selected: boolean
  zoom: number
}

/** Auflösung, mit der eine Seite gerastert wird — genug, um beim Reinzoomen scharf zu bleiben. */
const RENDER_SCALE = 2

/** Wie ImageBlock, nur dass das Bild nicht aus einer fertigen Datei kommt, sondern bei jedem
 *  Öffnen aus der Original-PDF gerastert wird — siehe pdfElements() in insert.ts. */
export function PdfPageBlock({ el, sectionPath, selected, zoom }: Props): React.ReactElement {
  const commit = useStore((s) => s.commit)
  const patchEl = useStore((s) => s.patchEl)
  const selection = useStore((s) => s.selection)
  const setSelection = useStore((s) => s.setSelection)
  const canvasRef = useRef<HTMLCanvasElement>(null)
  const blockRef = useRef<HTMLDivElement>(null)
  const [failed, setFailed] = useState(false)
  // Gerastert wird nur, was in der Nähe des sichtbaren Bereichs liegt. Die Seiten einer langen PDF
  // stehen untereinander — der Rest wäre reine Verschwendung und blockierte beim Öffnen alles.
  const [near, setNear] = useState(false)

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
        release = await acquireRenderSlot()
        const target = canvasRef.current
        if (cancelled || !target) return
        const viewport = page.getViewport({ scale: RENDER_SCALE })
        target.width = Math.ceil(viewport.width)
        target.height = Math.ceil(viewport.height)
        const context = target.getContext('2d')
        if (!context) return
        // pdf.js zeichnet nur den bedruckten Bereich, nie den Papierhintergrund selbst — ohne
        // die weiße Füllung blieben Ränder transparent statt weiß.
        context.fillStyle = '#ffffff'
        context.fillRect(0, 0, target.width, target.height)
        const render = page.render({ canvas: target, canvasContext: context, viewport })
        task = render
        await render.promise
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
  }, [sectionPath, el.asset, el.page, near])

  const drag = (e: React.PointerEvent): void => {
    if (e.pointerType === 'pen' || e.button !== 0) return
    e.stopPropagation()
    // Ist die Seite schon Teil einer Mehrfachauswahl, bleibt die Gruppe erhalten (sonst würde
    // jeder Griff die Auswahl sofort auf sich allein zurücksetzen).
    if (!selection.includes(el.id)) setSelection([el.id])
    startGroupDrag(e, el.id, zoom)
  }

  const resize = (e: React.PointerEvent): void => {
    if (e.pointerType === 'pen' || e.button !== 0) return
    e.stopPropagation()
    const before = { w: el.w, h: el.h }
    const ratio = el.h / el.w
    const originX = e.clientX
    let latest = before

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
      <div className="image-block-resize" onPointerDown={resize} title="Größe ändern" />
    </div>
  )
}
