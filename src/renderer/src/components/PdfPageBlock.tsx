import { useEffect, useRef, useState } from 'react'
import * as pdfjs from 'pdfjs-dist'
import type { PdfPageElement } from '@shared/types.js'
import { useStore } from '../store.js'
import { startGroupDrag } from '../util/groupDrag.js'

interface Props {
  el: PdfPageElement
  sectionPath: string
  selected: boolean
  zoom: number
}

/** Auflösung, mit der eine Seite gerastert wird — genug, um beim Reinzoomen scharf zu bleiben. */
const RENDER_SCALE = 2

/**
 * Ein pdf.js-Dokument pro geöffneter PDF, nicht pro Seiten-Element: eine 100-seitige Vorlesung
 * liegt als 100 Elemente auf der Seite, soll aber nur einmal geparst werden. Lebt nur für die
 * Dauer der Sitzung im Speicher, kein Problem bei der überschaubaren Zahl an PDFs pro Notizbuch.
 */
const docCache = new Map<string, Promise<pdfjs.PDFDocumentProxy>>()

/**
 * Die Bytes kommen bewusst per IPC statt per pdf.js-eigenem fetch() gegen notes-asset:// — pdf.js
 * fetcht im Worker, und das gegen ein privilegiertes Custom-Schema per fetch() verlässlich
 * CORS-frei zu bekommen, ist ein Fass ohne Boden. importAsset/readPage laufen längst so, hier
 * also derselbe bewährte Weg statt eines neuen, wackligen.
 */
function loadDoc(sectionPath: string, asset: string): Promise<pdfjs.PDFDocumentProxy> {
  const key = `${sectionPath}/${asset}`
  let doc = docCache.get(key)
  if (!doc) {
    doc = window.notes
      .readAsset(sectionPath, asset)
      .then((bytes) => pdfjs.getDocument({ data: bytes }).promise)
    doc.catch(() => docCache.delete(key))
    docCache.set(key, doc)
  }
  return doc
}

/** Wie ImageBlock, nur dass das Bild nicht aus einer fertigen Datei kommt, sondern bei jedem
 *  Öffnen aus der Original-PDF gerastert wird — siehe pdfElements() in insert.ts. */
export function PdfPageBlock({ el, sectionPath, selected, zoom }: Props): React.ReactElement {
  const commit = useStore((s) => s.commit)
  const patchEl = useStore((s) => s.patchEl)
  const selection = useStore((s) => s.selection)
  const setSelection = useStore((s) => s.setSelection)
  const canvasRef = useRef<HTMLCanvasElement>(null)
  const [failed, setFailed] = useState(false)

  useEffect(() => {
    let cancelled = false
    setFailed(false)
    loadDoc(sectionPath, el.asset)
      .then((doc) => doc.getPage(el.page))
      .then(async (page) => {
        const canvas = canvasRef.current
        if (cancelled || !canvas) return
        const viewport = page.getViewport({ scale: RENDER_SCALE })
        canvas.width = Math.ceil(viewport.width)
        canvas.height = Math.ceil(viewport.height)
        const context = canvas.getContext('2d')
        if (!context) return
        // pdf.js zeichnet nur den bedruckten Bereich, nie den Papierhintergrund selbst — ohne
        // die weiße Füllung blieben Ränder transparent statt weiß.
        context.fillStyle = '#ffffff'
        context.fillRect(0, 0, canvas.width, canvas.height)
        await page.render({ canvas, canvasContext: context, viewport }).promise
      })
      .catch(() => {
        if (!cancelled) setFailed(true)
      })
    return () => {
      cancelled = true
    }
  }, [sectionPath, el.asset, el.page])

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
