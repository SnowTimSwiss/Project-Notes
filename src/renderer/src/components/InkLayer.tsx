import { forwardRef, useEffect, useImperativeHandle, useRef } from 'react'
import type { InkTool, Stroke } from '@shared/types.js'
import {
  bboxOf,
  drawStroke,
  flatten,
  strokeIntersectsRect,
  toPage,
  type RawPoint,
  type Viewport
} from '../canvas/ink.js'

export interface InkHandle {
  begin(pt: RawPoint, style: { tool: InkTool; color: string; size: number }): void
  extend(pt: RawPoint): void
  finish(): { stroke: Stroke } | null
  cancel(): void
}

interface Props {
  strokes: Stroke[]
  viewport: Viewport
}

function fitCanvas(canvas: HTMLCanvasElement): CanvasRenderingContext2D | null {
  const dpr = window.devicePixelRatio || 1
  const rect = canvas.getBoundingClientRect()
  const w = Math.max(1, Math.round(rect.width * dpr))
  const h = Math.max(1, Math.round(rect.height * dpr))
  if (canvas.width !== w || canvas.height !== h) {
    canvas.width = w
    canvas.height = h
  }
  const ctx = canvas.getContext('2d')
  if (!ctx) return null
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0)
  return ctx
}

export const InkLayer = forwardRef<InkHandle, Props>(function InkLayer({ strokes, viewport }, ref) {
  const committedRef = useRef<HTMLCanvasElement>(null)
  const liveRef = useRef<HTMLCanvasElement>(null)
  const live = useRef<{ points: RawPoint[]; style: Parameters<InkHandle['begin']>[1] } | null>(null)
  const frame = useRef<number | null>(null)
  const redrawAll = useRef<() => void>(() => {})
  // Was zuletzt auf die feste Ebene gezeichnet wurde — damit ein neuer Strich nur angehängt
  // werden muss, statt alle Striche neu zu malen.
  const drawn = useRef<{ strokes: Stroke[]; viewport: Viewport; w: number; h: number } | null>(null)

  const drawCommitted = (): void => {
    const canvas = committedRef.current
    if (!canvas) return
    const ctx = fitCanvas(canvas)
    if (!ctx) return
    const rect = canvas.getBoundingClientRect()

    // Schnellpfad: gleicher Ausschnitt, Strichliste nur um neue Striche am Ende erweitert
    // (typisch beim Schreiben) → nur die neuen Striche dazuzeichnen.
    const prev = drawn.current
    if (
      prev &&
      prev.viewport === viewport &&
      prev.w === rect.width &&
      prev.h === rect.height &&
      strokes.length > prev.strokes.length &&
      prev.strokes.every((s, i) => s === strokes[i])
    ) {
      for (let i = prev.strokes.length; i < strokes.length; i++) drawStroke(ctx, strokes[i], viewport)
      drawn.current = { strokes, viewport, w: rect.width, h: rect.height }
      return
    }

    ctx.clearRect(0, 0, rect.width, rect.height)
    drawn.current = { strokes, viewport, w: rect.width, h: rect.height }

    const [x0, y0] = toPage(viewport, 0, 0)
    const [x1, y1] = toPage(viewport, rect.width, rect.height)
    const visible = { x0, y0, x1, y1 }

    for (const stroke of strokes) {
      if (strokeIntersectsRect(stroke, visible)) drawStroke(ctx, stroke, viewport)
    }
  }

  const drawLive = (): void => {
    const canvas = liveRef.current
    if (!canvas) return
    const ctx = fitCanvas(canvas)
    if (!ctx) return
    const rect = canvas.getBoundingClientRect()
    ctx.clearRect(0, 0, rect.width, rect.height)

    const current = live.current
    if (!current || current.points.length < 2) return
    drawStroke(
      ctx,
      {
        id: 'live',
        tool: current.style.tool,
        color: current.style.color,
        size: current.style.size,
        points: flatten(current.points),
        bbox: [0, 0, 0, 0]
      },
      viewport,
      { last: false }
    )
  }

  const scheduleLive = (): void => {
    if (frame.current != null) return
    frame.current = requestAnimationFrame(() => {
      frame.current = null
      drawLive()
    })
  }

  useEffect(drawCommitted, [strokes, viewport])

  useEffect(() => {
    const observer = new ResizeObserver(() => {
      drawCommitted()
      drawLive()
    })
    if (committedRef.current) observer.observe(committedRef.current)
    return () => observer.disconnect()
  })

  // Die Zeichenfunktionen hängen am aktuellen Render — für die Ereignis-Listener unten, die nur
  // einmal registriert werden, muss der jeweils frische Stand über eine Ref erreichbar sein.
  useEffect(() => {
    redrawAll.current = (): void => {
      drawCommitted()
      drawLive()
    }
  })

  // Nach einem GPU-Reset (Standby, Treiberabsturz) ist der Inhalt beider Ebenen verloren: die
  // Striche wären weg, obwohl sie in der Datei stehen. Also komplett neu zeichnen.
  useEffect(() => {
    const again = (): void => redrawAll.current()
    // Ohne preventDefault stellt Chromium den 2D-Kontext gar nicht erst wieder her.
    const keepContext = (e: Event): void => e.preventDefault()
    const canvases = [committedRef.current, liveRef.current].filter((c) => c !== null)

    for (const canvas of canvases) {
      canvas.addEventListener('contextlost', keepContext)
      canvas.addEventListener('contextrestored', again)
    }
    const offRestore = window.notes.onDisplayRestore(again)

    return () => {
      for (const canvas of canvases) {
        canvas.removeEventListener('contextlost', keepContext)
        canvas.removeEventListener('contextrestored', again)
      }
      offRestore()
    }
  }, [])

  useImperativeHandle(ref, () => ({
    begin(pt, style) {
      live.current = { points: [pt], style }
      scheduleLive()
    },
    extend(pt) {
      if (!live.current) return
      live.current.points.push(pt)
      scheduleLive()
    },
    finish() {
      const current = live.current
      live.current = null
      drawLive()
      if (!current || current.points.length < 2) return null
      const points = flatten(current.points)
      return {
        stroke: {
          id: '',
          tool: current.style.tool,
          color: current.style.color,
          size: current.style.size,
          points,
          bbox: bboxOf(points)
        }
      }
    },
    cancel() {
      live.current = null
      drawLive()
    }
  }))

  return (
    <>
      <canvas ref={committedRef} className="ink-canvas" />
      <canvas ref={liveRef} className="ink-canvas" />
    </>
  )
})
