import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'

export type MenuEntry =
  | { kind: 'item'; label: string; icon?: React.ReactElement; danger?: boolean; onSelect: () => void }
  | { kind: 'colors'; label: string; current?: string; colors: string[]; onPick: (color: string | null) => void }
  | { kind: 'sep' }

export interface MenuState {
  x: number
  y: number
  title?: string
  entries: MenuEntry[]
}

const MARGIN = 6

/**
 * Kontextmenü am Mauszeiger. Ersetzt die Mülleimer-Knöpfe in den Listen: sichtbar bleibt nur der
 * Name, alles Seltene (löschen, umbenennen, Farbe) steckt hinter der rechten Maustaste.
 */
export function ContextMenu({ state, onClose }: { state: MenuState; onClose: () => void }): React.ReactElement {
  const box = useRef<HTMLDivElement>(null)
  const [pos, setPos] = useState({ left: state.x, top: state.y })

  // Am Bildschirmrand klappt das Menü nach innen, statt abgeschnitten zu werden.
  useLayoutEffect(() => {
    const node = box.current
    if (!node) return
    const { width, height } = node.getBoundingClientRect()
    setPos({
      left: Math.max(MARGIN, Math.min(state.x, window.innerWidth - width - MARGIN)),
      top: Math.max(MARGIN, Math.min(state.y, window.innerHeight - height - MARGIN))
    })
  }, [state.x, state.y, state.entries])

  useEffect(() => {
    // Capture-Phase: Escape schließt nur das Menü und darf nicht zusätzlich das Werkzeug
    // zurücksetzen (globaler Handler in App).
    const onKey = (e: KeyboardEvent): void => {
      if (e.key !== 'Escape') return
      e.stopPropagation()
      onClose()
    }
    const onDown = (e: MouseEvent): void => {
      if (!box.current?.contains(e.target as Node)) onClose()
    }
    window.addEventListener('keydown', onKey, true)
    window.addEventListener('mousedown', onDown, true)
    window.addEventListener('blur', onClose)
    return () => {
      window.removeEventListener('keydown', onKey, true)
      window.removeEventListener('mousedown', onDown, true)
      window.removeEventListener('blur', onClose)
    }
  }, [onClose])

  return createPortal(
    <div className="context-menu" ref={box} style={pos} onContextMenu={(e) => e.preventDefault()}>
      {state.title && <div className="context-menu-title">{state.title}</div>}
      {state.entries.map((entry, i) => {
        if (entry.kind === 'sep') return <div key={i} className="context-menu-sep" />
        if (entry.kind === 'colors') {
          return (
            <div key={i} className="context-menu-colors">
              <span className="context-menu-colors-label">{entry.label}</span>
              <span className="context-menu-swatches">
                {entry.colors.map((c) => (
                  <button
                    key={c}
                    className={`swatch small${entry.current === c ? ' is-active' : ''}`}
                    style={{ background: c }}
                    title={c}
                    onClick={() => {
                      entry.onPick(c)
                      onClose()
                    }}
                  />
                ))}
                <button
                  className="swatch small swatch-none"
                  title="Farbe entfernen"
                  onClick={() => {
                    entry.onPick(null)
                    onClose()
                  }}
                >
                  ×
                </button>
              </span>
            </div>
          )
        }
        return (
          <button
            key={i}
            className={`context-menu-item${entry.danger ? ' is-danger' : ''}`}
            onClick={() => {
              onClose()
              entry.onSelect()
            }}
          >
            {entry.icon && <span className="context-menu-icon">{entry.icon}</span>}
            <span>{entry.label}</span>
          </button>
        )
      })}
    </div>,
    document.body
  )
}
