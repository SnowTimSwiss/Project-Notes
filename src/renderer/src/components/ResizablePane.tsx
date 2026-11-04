import { useCallback, useEffect, useRef } from 'react'

interface ResizablePaneProps {
  width: number
  minWidth: number
  maxWidth: number
  collapsed: boolean
  onWidthChange: (width: number) => void
  collapsedLabel: string
  onExpand: () => void
  /** An welcher Seite des Fensters die Spalte klebt; bestimmt Ziehrichtung und Rahmen. */
  side?: 'left' | 'right'
  children: React.ReactNode
}

/** Verstellbare, einklappbare Seitenspalte. Eingeklappt bleibt ein schmaler Streifen mit
 *  gedrehtem Label übrig, ein Klick darauf blendet die Spalte wieder ein. */
export function ResizablePane({
  width,
  minWidth,
  maxWidth,
  collapsed,
  onWidthChange,
  collapsedLabel,
  onExpand,
  side = 'left',
  children
}: ResizablePaneProps): React.ReactElement {
  const drag = useRef<{ startX: number; startWidth: number } | null>(null)

  const onPointerMove = useCallback(
    (e: PointerEvent) => {
      const d = drag.current
      if (!d) return
      // Rechts liegt der Griff an der linken Kante: nach links ziehen macht die Spalte breiter,
      // die Zeigerbewegung zählt also mit umgekehrtem Vorzeichen.
      const delta = (e.clientX - d.startX) * (side === 'right' ? -1 : 1)
      onWidthChange(Math.min(maxWidth, Math.max(minWidth, d.startWidth + delta)))
    },
    [minWidth, maxWidth, onWidthChange, side]
  )

  const stopDrag = useCallback(() => {
    drag.current = null
    window.removeEventListener('pointermove', onPointerMove)
    window.removeEventListener('pointerup', stopDrag)
  }, [onPointerMove])

  useEffect(() => stopDrag, [stopDrag])

  const startDrag = (e: React.PointerEvent): void => {
    drag.current = { startX: e.clientX, startWidth: width }
    window.addEventListener('pointermove', onPointerMove)
    window.addEventListener('pointerup', stopDrag)
  }

  if (collapsed) {
    return (
      <button
        className={`pane-collapsed is-${side}`}
        onClick={onExpand}
        title={`${collapsedLabel} einblenden`}
      >
        <span className="pane-collapsed-chevron">{side === 'right' ? '‹' : '›'}</span>
        <span className="pane-collapsed-label">{collapsedLabel}</span>
      </button>
    )
  }

  return (
    <div className={`pane-wrap is-${side}`} style={{ width }}>
      <div className="pane-content">{children}</div>
      <div className="pane-handle" onPointerDown={startDrag} />
    </div>
  )
}
